//! Kernels on the SD card. An update goes next to the running kernel and is started once, by way of tryboot.txt, which
//! the firmware reads instead of config.txt after a restart with a flag. Only a kernel that works then puts itself
//! into config.txt, in one write of a single sector. Until then every other start brings the old one back.

use crate::{date, global::Global, println, restart, sd::{self, Card, Stream}, time};
use alloc::{collections::VecDeque, string::String, vec, vec::Vec};
use core::cell::Cell;
use core::task::{Poll, ready};
use luneo_beam_games::{Files, Library, Load, State};
use luneo_beam_home::{Answer, Fault};
use luneo_beam_menu::{FILE_LEN, PART, Settings};
use luneo_beam_proto as proto;
use luneo_beam_saves::{BLOCK, HEAD, Room, Run, head, unpack};
use embedded_sdmmc::{Block, BlockDevice, BlockIdx, Mode, TimeSource, Timestamp, VolumeIdx, VolumeManager};
use luneo_beam_update::{MAX_CONFIG, Update, config};

const CONFIG: &str = "CONFIG.TXT";
const TRIAL: &str = "TRYBOOT.TXT";
/// Written in turn, so that one is whole when the power goes.
const SETTINGS: [&str; 2] = ["BEAM-A.CFG", "BEAM-B.CFG"];
/// The public key that updates have to be signed with. The owner of the card may put another one there.
const KEY: &str = "UPDATE.PUB";
/// A kernel is larger than this.
const LEAST_KERNEL: u32 = 64 << 10;

#[derive(Debug)]
#[allow(dead_code)] // read by Debug
pub enum Error {
    Card(sd::Error),
    Files(embedded_sdmmc::Error<sd::Error>),
    /// A config without a usable line for the kernel, or too long.
    Config,
    /// The card gives back something else than was written.
    Verify,
    /// There is no other kernel.
    NoKernel,
    Restart(crate::mailbox::Error),
    Fault(Fault),
}

impl From<embedded_sdmmc::Error<sd::Error>> for Error {
    fn from(e: embedded_sdmmc::Error<sd::Error>) -> Self {
        Self::Files(e)
    }
}

/// What the router said, as a clock on the wall shows it: so other systems have it on their cards.
struct Clock;
impl TimeSource for Clock {
    fn get_timestamp(&self) -> Timestamp {
        match date::zone().local(date::now()) {
            // Entries of embedded-sdmmc can't be without a date.
            0 => Timestamp { year_since_1970: 56, zero_indexed_month: 0, zero_indexed_day: 0, hours: 0, minutes: 0, seconds: 0 },
            now => {
                let [day, clock] = luneo_beam_files::dos_time(now);
                Timestamp::from_fat(day, clock)
            }
        }
    }
}

type Directory<'a> = embedded_sdmmc::Directory<'a, Card, Clock, 4, 4, 1>;

fn with_card<T>(f: impl FnOnce(&Directory) -> Result<T, Error>) -> Result<T, Error> {
    let manager = VolumeManager::new(Card::new().map_err(Error::Card)?, Clock);
    let volume = manager.open_volume(VolumeIdx(0))?;
    let root = volume.open_root_dir()?;
    f(&root)
}

struct Config {
    data: [u8; MAX_CONFIG],
    len: usize,
}

impl Config {
    fn read(root: &Directory, name: &str) -> Result<Self, Error> {
        let file = root.open_file_in_dir(name, Mode::ReadOnly)?;
        let mut data = [0; MAX_CONFIG];
        let len = file.length() as usize;
        if len > MAX_CONFIG {
            return Err(Error::Config);
        }
        let mut got = 0;
        while got < len {
            match file.read(&mut data[got..len])? {
                0 => return Err(Error::Verify),
                n => got += n,
            }
        }
        Ok(Self { data, len })
    }

    fn text(&self) -> &[u8] {
        &self.data[..self.len]
    }
}

fn verify(root: &Directory, name: &str, mut want: &[u8]) -> Result<(), Error> {
    let file = root.open_file_in_dir(name, Mode::ReadOnly)?;
    if file.length() as usize != want.len() {
        return Err(Error::Verify);
    }
    let mut block = [0; 512];
    while !want.is_empty() {
        let n = file.read(&mut block)?;
        if n == 0 || want.get(..n) != Some(&block[..n]) {
            return Err(Error::Verify);
        }
        want = &want[n..];
    }
    Ok(())
}

fn replace(root: &Directory, name: &str, data: &[u8]) -> Result<(), Error> {
    let file = root.open_file_in_dir(name, Mode::ReadWriteCreateOrTruncate)?;
    // A kernel takes longer than the watchdog waits, a piece never does.
    for piece in data.chunks(32 << 10) {
        file.write(piece)?;
        restart::watchdog();
    }
    file.close()?;
    verify(root, name, data)?;
    restart::watchdog();
    Ok(())
}

/// Writes the kernel into the unused place and a tryboot.txt that starts it.
pub fn install(update: &Update) -> Result<(), Error> {
    with_card(|root| {
        let current = Config::read(root, CONFIG)?;
        let other = 1 - config::kernel(current.text()).ok_or(Error::Config)?;
        let from = if update.config.is_empty() { current.text() } else { update.config };
        let start = update.start.and_then(|i| proto::Mode::PRESETS.get(i as usize)).map(|(name, _)| *name);
        let mut trial = [0; MAX_CONFIG];
        let len = config::make(from, other, update.build, start, &mut trial).ok_or(Error::Config)?;
        replace(root, config::KERNELS[other], update.kernel)?;
        replace(root, TRIAL, &trial[..len])?;
        // The newer word counts, and the one in our own file would win.
        match read_settings(root) {
            Some(mut settings) if start.is_some() && settings.start.is_some() => {
                (settings.start, settings.number) = (None, settings.number.wrapping_add(1));
                write_settings(root, &settings)
            }
            _ => Ok(()),
        }
    })
}

/// Makes the other kernel the one for the next trial. It stays if it works, like an update.
pub fn previous() -> Result<(), Error> {
    with_card(|root| {
        let current = Config::read(root, CONFIG)?;
        let other = 1 - config::kernel(current.text()).ok_or(Error::Config)?;
        if root.open_file_in_dir(config::KERNELS[other], Mode::ReadOnly).map_or(0, |f| f.length()) < LEAST_KERNEL {
            return Err(Error::NoKernel);
        }
        let mut trial = [0; MAX_CONFIG];
        // Nobody noted when it was built.
        let len = config::make(current.text(), other, 0, None, &mut trial).ok_or(Error::Config)?;
        replace(root, TRIAL, &trial[..len])
    })
}

/// The key on the card. `Ok(None)`: there is no card or no such file, `Err`: the file has no key in it, so no update is right.
pub fn update_key() -> Result<Option<[u8; 32]>, ()> {
    let found = with_card(|root| {
        let file = match root.open_file_in_dir(KEY, Mode::ReadOnly) {
            Err(embedded_sdmmc::Error::NotFound) => return Ok(None),
            file => file?,
        };
        let mut data = [0; 80];
        let mut got = 0;
        while got < data.len() {
            match file.read(&mut data[got..])? {
                0 => break,
                n => got += n,
            }
        }
        Ok(Some(luneo_beam_update::public_key(&data[..got])))
    });
    match found {
        Ok(None) | Err(Error::Card(_)) => Ok(None),
        Ok(Some(Some(key))) => Ok(Some(key)),
        // Also if it can't be read: the built-in key must not come in by a fault of the card.
        Ok(Some(None)) | Err(_) => Err(()),
    }
}

/// What was set with the remote; `None` if nothing was.
pub fn settings() -> Option<Settings> {
    with_card(|root| Ok(read_settings(root))).ok()?
}

pub fn save(settings: &Settings) -> Result<(), Error> {
    with_card(|root| write_settings(root, settings))
}

fn read_settings(root: &Directory) -> Option<Settings> {
    let read = |name, most: usize| {
        let file = root.open_file_in_dir(name, Mode::ReadOnly).ok()?;
        let mut data = [0; FILE_LEN];
        // Those of older kernels are shorter.
        let n = file.read(&mut data[..most]).ok()?;
        Settings::read(&data[..n])
    };
    let newer = |most| match SETTINGS.map(|name| read(name, most)) {
        [Some(a), Some(b)] => Some(if a.number.wrapping_sub(b.number) as i32 > 0 { a } else { b }),
        [a, b] => a.or(b),
    };
    // An older kernel writes only the first two parts, and the third one doesn't fit to them any more.
    newer(FILE_LEN).or_else(|| newer(2 * PART))
}

fn write_settings(root: &Directory, settings: &Settings) -> Result<(), Error> {
    let (name, data) = (SETTINGS[settings.number as usize % 2], settings.write());
    let file = root.open_file_in_dir(name, Mode::ReadWriteCreateOrAppend)?;
    // Always as long: once the file is there, only this one sector and the time in its entry change.
    file.seek_from_start(0)?;
    file.write(&data)?;
    file.close()?;
    verify(root, name, &data)
}

/// Makes the kernel on trial the one that always starts. Returns its build.
pub fn confirm() -> Result<u64, Error> {
    with_card(|root| {
        let mut trial = Config::read(root, TRIAL)?;
        config::kernel(trial.text()).ok_or(Error::Config)?;
        let file = root.open_file_in_dir(CONFIG, Mode::ReadWriteAppend)?;
        // Never shorter, so that a single sector is all that has to change.
        let len = trial.len.max(file.length() as usize);
        if len > MAX_CONFIG {
            return Err(Error::Config);
        }
        trial.data[trial.len..len].fill(b'\n');
        trial.len = len;
        file.seek_from_start(0)?;
        file.write(trial.text())?;
        file.close()?;
        verify(root, CONFIG, trial.text())?;
        Ok(config::build(trial.text()))
    })
}

/// The mode to begin with, if one is set. A kernel on trial has its own config.
pub fn start_mode(trial: bool) -> Result<Option<proto::Mode>, Error> {
    with_card(|root| {
        let config = Config::read(root, if trial { TRIAL } else { CONFIG })?;
        config::start(config.text()).map(|name| proto::Mode::from_name(name).ok_or(Error::Config)).transpose()
    })
}

/// Whether config.txt wants pictures from the network from the start.
pub fn receive(trial: bool) -> bool {
    with_card(|root| Ok(config::receive(Config::read(root, if trial { TRIAL } else { CONFIG })?.text()))).unwrap_or(false)
}

/// The build that always starts.
pub fn build() -> Result<u64, Error> {
    with_card(|root| Ok(config::build(Config::read(root, CONFIG)?.text())))
}

/// Reading for games goes on for this long in a turn of the main loop, and then for the block that has begun (0.3 ms): the
/// sound has 4 ms.
const PIECE_US: u64 = 1000;

/// The card counts as gone after this many faults in a row.
const TRIES: u32 = 3;
/// What somebody has begun with the card's folders is given up when nobody asks for it any more.
const LEFT_US: u64 = 200_000;
/// So long after the last change of the folders what follows from it is done.
const SETTLED_US: u64 = 1_000_000;

/// All files and folders on the card, with long names.
pub type Tree = luneo_beam_files::Files<Card>;

/// Who asks for something in the card's folders: one at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum User {
    Shell,
    Play,
    /// The C64's letters for the shell.
    Letters,
    Tidy,
    /// Counts what is free. Everybody else goes first.
    Count,
    /// The menu, for the files of an app.
    Menu,
    /// The server for SSH.
    Remote,
    /// `sftp`.
    Files,
    /// A game or an app, for itself.
    Guest,
    /// The settings of the games.
    Notes,
    /// The questions of a test. Not the shell's: they would drop what that is just writing.
    #[cfg(feature = "test-keys")]
    Test,
}

static LIBRARY: Global<Library> = Global::new(Library::new());

/// The second folder in capitals: made with both, it gets a long name and another short one, and `states` only knows these.
pub fn saves_folder(folder: &str) -> String {
    alloc::format!("/saves/{}", folder.to_ascii_uppercase())
}

fn room_path(folder: &str, name: &str) -> String {
    alloc::format!("{}/{name}", saves_folder(folder))
}

/// The games on the card, and the card for reading them, a piece in every turn of the main loop.
pub struct Shelf {
    library: &'static mut Library,
    /// While the card answers.
    files: Option<Files<Card>>,
    /// Somebody wants the list from the beginning.
    wanted: Cell<bool>,
    /// When the reading began, and how long the longest piece took.
    began: u64,
    longest: u64,
    /// States on their way to the card, the first one first.
    saves: VecDeque<Save>,
    /// Where files are for which there is room, as of which start of the card.
    rooms: Vec<(String, u32, Room)>,
    tree: Option<Tree>,
    /// The start of the card that it knows of.
    tree_of: u32,
    /// How long `tree` and those who read and write past it had the card in this turn, and the longest of all turns since `longest_turn`.
    spent: u64,
    most: u64,
    /// A game with sound runs: nobody may have the card for longer than a piece in each turn.
    pub careful: bool,
    user: (User, u64),
    faults: u32,
    /// When `tree` last changed something, until everything is done that follows from it.
    changed: Option<u64>,
    /// The list of games may not be right any more.
    old: bool,
    /// Grows whenever there are other states than before.
    states: u32,
    /// What `tree` is changing is the room for the first one of `saves`.
    reserves: bool,
    /// Somebody has got an answer that wasn't counted.
    counts: bool,
    /// The last one for a part of a file, and the last of them that failed.
    tickets: (u32, u32),
}

/// A saved state for the card, or its room.
struct Save {
    folder: &'static str,
    name: String,
    /// Whole blocks.
    data: Vec<u8>,
    /// Blocks that are written, and the ones that are on their way.
    at: usize,
    stream: Option<(Stream, usize)>,
    tries: u32,
    began: u64,
    /// Number of the state if a person waits for it.
    asked: Option<u8>,
    part: Option<Part>,
    /// Blocks its file is to have, so that a longer one finds its place, too.
    room: usize,
}

/// Blocks in the middle of a file, instead of a state.
#[derive(Clone, Copy)]
struct Part {
    first: usize,
    ticket: u32,
}

impl Shelf {
    /// # Safety
    /// Once.
    pub unsafe fn new() -> Self {
        Self {
            // SAFETY: the caller calls once.
            library: unsafe { LIBRARY.get() },
            files: None, wanted: Cell::new(false), began: 0, longest: 0, saves: VecDeque::new(), rooms: Vec::new(),
            tree: None, tree_of: 0, spent: 0, most: 0, careful: false, user: (User::Shell, 0), faults: 0, changed: None, old: false, states: 0, reserves: false, counts: false, tickets: (0, 0),
        }
    }

    pub fn library(&self) -> &Library {
        self.library
    }

    /// Reads the list from the card, from the next turn on.
    pub fn read(&self) {
        self.wanted.set(true);
    }

    /// Writes a state while everything goes on; `poll` tells when it is there. Its file gets `room` blocks at least.
    pub fn save(&mut self, folder: &'static str, name: String, data: Vec<u8>, room: usize, asked: Option<u8>) {
        // Only the newest counts, unless the older one has begun.
        self.saves.retain(|s| s.name != name || s.at > 0 || s.stream.is_some() || s.part.is_some());
        let room = room.max(data.len() / BLOCK);
        self.saves.push_back(Save { folder, name, data, at: 0, stream: None, tries: 0, began: time::micros(), asked, part: None, room });
    }

    /// Writes whole blocks into a file beside the states, from block `first` on. What it returns is for `is_written`.
    pub fn write_part(&mut self, folder: &'static str, name: &str, blocks: usize, first: usize, data: Vec<u8>) -> u32 {
        self.tickets.0 = self.tickets.0.wrapping_add(1).max(1);
        let part = Some(Part { first, ticket: self.tickets.0 });
        self.saves.push_back(Save { folder, name: name.into(), data, at: 0, stream: None, tries: 0, began: time::micros(), asked: None, part, room: blocks });
        self.tickets.0
    }

    pub fn is_written(&self, ticket: u32) -> Poll<bool> {
        if self.saves.iter().any(|s| s.part.is_some_and(|p| p.ticket == ticket)) { Poll::Pending } else { Poll::Ready(self.tickets.1 != ticket) }
    }

    /// Reads the same, for a piece of time: how many blocks there were for `data`.
    pub fn read_part(&mut self, folder: &'static str, name: &str, blocks: usize, first: usize, data: &mut [u8]) -> Answer<usize> {
        let known = ready!(self.room(folder, name, blocks))?;
        if known < first {
            return Poll::Ready(Err(Fault::NoCard));
        }
        // What is being changed there has the card.
        if !self.saves.is_empty() || self.tree.as_ref().is_some_and(|t| t.is_changing()) || self.is_spent() {
            return Poll::Pending;
        }
        let (start, end) = (time::micros(), time::micros() + self.budget());
        let Some(room) = self.known(name, blocks) else { return Poll::Pending };
        let mut read = || -> Result<usize, Error> {
            let mut done = 0;
            for piece in data.chunks_exact_mut(BLOCK) {
                let run = room.at(first + done).ok_or(Error::Verify)?;
                let mut block = [Block::new()];
                Card::started().and_then(|c| c.read(&mut block, BlockIdx(run.start))).map_err(Error::Card)?;
                piece.copy_from_slice(&block[0].contents);
                done += 1;
                if time::micros() > end {
                    break;
                }
            }
            Ok(done)
        };
        let done = read();
        self.spent += time::micros() - start;
        Poll::Ready(done.map_err(|e| {
            println!("{name}: {e:?}");
            Fault::NoCard
        }))
    }

    /// In this turn nobody may go on as if nothing was: whoever has had the card already waits.
    fn is_spent(&self) -> bool {
        self.careful && self.spent >= PIECE_US
    }

    fn budget(&self) -> u64 {
        if self.careful { PIECE_US.saturating_sub(self.spent) } else { PIECE_US }
    }

    /// The longest time that the card took in one turn, since the last time somebody asked.
    pub fn longest_turn(&mut self) -> u64 {
        core::mem::take(&mut self.most)
    }

    /// Waits until all states are written, for a second at most: before a restart, or for reading them.
    pub fn finish(&mut self) {
        let end = time::micros() + 1_000_000;
        while !self.saves.is_empty() && time::micros() < end {
            self.write();
        }
    }

    /// A state is on its way to the card, or waits for that: nobody else may use it.
    pub fn is_writing(&self) -> bool {
        !self.saves.is_empty()
    }

    /// Nothing is on its way to the card, and nothing follows from what was written.
    #[cfg(feature = "test-keys")]
    pub fn is_quiet(&self) -> bool {
        self.saves.is_empty() && self.changed.is_none() && !self.tree.as_ref().is_some_and(|t| t.is_changing() || t.is_untidy())
    }

    /// Nothing is left half done on the card: before a restart. The watchdog ends it if the card hangs.
    pub fn sync(&mut self) {
        self.finish();
        if let Some(tree) = self.tree.as_mut().filter(|t| t.is_changing()) {
            tree.finish();
        }
        let end = time::micros() + 1_000_000;
        while self.tree.as_ref().is_some_and(|t| t.is_untidy()) && time::micros() < end {
            // No turn of the main loop ends here.
            self.spent = 0;
            if self.tree(User::Tidy, |t| t.tidy()).is_ready() {
                break;
            }
        }
        println!("card: {}", if self.saves.is_empty() && !self.tree.as_ref().is_some_and(|t| t.is_changing() || t.is_untidy()) { "all written" } else { "not all written" });
    }

    fn known(&self, name: &str, blocks: usize) -> Option<&Room> {
        self.rooms.iter().find(|(n, start, room)| n == name && *start == sd::starts() && room.blocks() >= blocks).map(|(.., room)| room)
    }

    /// Finds or makes room for a file, a piece in every turn: how many blocks it has. The same has to be asked again until there is an answer.
    pub fn room(&mut self, folder: &'static str, name: &str, blocks: usize) -> Answer<usize> {
        if let Some(room) = self.known(name, blocks) {
            return Poll::Ready(Ok(room.blocks()));
        }
        let runs = ready!(self.tree(User::Guest, |t| t.reserve(&room_path(folder, name), (blocks * BLOCK) as u64)))?;
        Poll::Ready(Ok(self.remember(name, runs)))
    }

    fn remember(&mut self, name: &str, runs: Vec<luneo_beam_files::Run>) -> usize {
        let room = Room(runs.into_iter().map(|(start, count)| Run { start, count }).collect());
        let blocks = room.blocks();
        println!("room for {name}: {blocks} blocks in {} pieces", room.0.len());
        self.rooms.retain(|(n, start, _)| n != name && *start == sd::starts());
        self.rooms.push((name.into(), sd::starts(), room));
        // How much is free is to be noted, too.
        self.changed.get_or_insert(time::micros());
        blocks
    }

    /// The next piece of the first state. `Some`: it is there, or never will be.
    fn write(&mut self) -> Option<(Option<u8>, Result<(), Error>)> {
        // What is being deleted may be the file of this state.
        let end = time::micros() + PIECE_US;
        while let Some(tree) = self.tree.as_mut().filter(|t| t.is_changing() && !self.reserves) {
            tree.go_on();
            if time::micros() > end {
                return None;
            }
        }
        let mut save = self.saves.pop_front()?;
        let blocks = save.data.len() / BLOCK;
        let mut step = || {
            if save.stream.is_none() {
                if self.known(&save.name, save.room).is_none() {
                    // Nobody else has the card as long as there is something to be written.
                    let done = self.ask_tree(PIECE_US, &mut |t| t.reserve(&room_path(save.folder, &save.name), (save.room * BLOCK) as u64));
                    self.reserves = done.is_pending();
                    let Poll::Ready(runs) = done else { return Ok(false) };
                    self.remember(&save.name, runs.map_err(Error::Fault)?);
                    return Ok(false);
                }
                let first = save.part.map_or(0, |p| p.first);
                let run = self.known(&save.name, save.room).and_then(|room| room.at(first + save.at)).ok_or(Error::Verify)?;
                let count = (run.count as usize).min(blocks - save.at).min(0xFFFF);
                save.stream = Some((Stream::new(run.start, count as u32), count));
            }
            let Some((stream, count)) = &mut save.stream else { return Ok(false) };
            if stream.poll(&save.data[save.at * BLOCK..][..*count * BLOCK]).map_err(Error::Card)? {
                save.at += *count;
                save.stream = None;
            }
            Ok(save.at == blocks)
        };
        let result = match step() {
            Ok(false) => {
                self.saves.push_front(save);
                return None;
            }
            Ok(true) if save.part.is_some() => Ok(()),
            Ok(true) => {
                self.states = self.states.wrapping_add(1);
                println!("{}: {} KB written in {} ms", save.name, save.data.len() >> 10, (time::micros() - save.began) / 1000);
                Ok(())
            }
            // From the beginning: it may be another card.
            Err(e) if save.tries < 3 => {
                println!("{} not written yet: {e:?}", save.name);
                (save.at, save.stream, save.tries) = (0, None, save.tries + 1);
                self.saves.push_front(save);
                return None;
            }
            Err(e) => {
                println!("{} not written: {e:?}", save.name);
                if let Some(part) = save.part {
                    self.tickets.1 = part.ticket;
                }
                Err(e)
            }
        };
        Some((save.asked, result))
    }

    /// Reads states in one piece: the first `HEAD` blocks of each, or `whole`. What isn't there or damaged is `None`.
    pub fn states(&mut self, folder: &str, names: &[String], whole: bool) -> Vec<Option<Vec<u8>>> {
        self.finish();
        let read = |card: Card| -> Result<Vec<Option<Vec<u8>>>, Error> {
            let manager = VolumeManager::new(card, Clock);
            let volume = manager.open_volume(VolumeIdx(0))?;
            let mut dir: Directory = volume.open_root_dir()?;
            for name in ["SAVES", folder] {
                match dir.change_dir(name) {
                    Err(embedded_sdmmc::Error::NotFound) => return Ok(vec![None; names.len()]),
                    done => done?,
                }
            }
            names.iter().map(|name| {
                let file = match dir.open_file_in_dir(name.as_str(), Mode::ReadOnly) {
                    Err(embedded_sdmmc::Error::NotFound) => return Ok(None),
                    file => file?,
                };
                let mut data = vec![0; HEAD * BLOCK];
                let mut got = 0;
                loop {
                    while got < data.len() {
                        match file.read(&mut data[got..]) {
                            Ok(0) | Err(embedded_sdmmc::Error::EndOfFile) => return Ok(None),
                            n => got += n?,
                        }
                    }
                    match head(&data) {
                        Some(head) if whole && data.len() == HEAD * BLOCK && head.state <= file.length() as usize && head.state > 0 => data.resize(head.blocks() * BLOCK, 0),
                        Some(_) if !whole || unpack(&data).is_some() => return Ok(Some(data)),
                        _ => return Ok(None),
                    }
                }
            }).collect()
        };
        let result = match Card::started().map_err(Error::Card).and_then(read) {
            Err(Error::Files(embedded_sdmmc::Error::DeviceError(_)) | Error::Card(_)) => Card::new().map_err(Error::Card).and_then(read),
            result => result,
        };
        result.unwrap_or_else(|e| {
            println!("states not read: {e:?}");
            vec![None; names.len()]
        })
    }

    /// Call in every turn of the main loop. `Some`: a state that a person saved is written, or not.
    pub fn poll(&mut self) -> Option<(u8, Result<(), Error>)> {
        // Before a game has sound turns may be longer.
        let spent = core::mem::take(&mut self.spent);
        if self.careful {
            self.most = self.most.max(spent);
        }
        // One at a time has the card.
        if !self.saves.is_empty() {
            let now = time::micros();
            let written = self.write();
            self.spent += time::micros() - now;
            let (asked, result) = written?;
            return Some((asked?, result));
        }
        if self.wanted.take() {
            (self.began, self.longest) = (time::micros(), 0);
            self.library.read();
            // Whoever asks may have put another card in.
            self.files = None;
        }
        if self.library.state() == State::Reading {
            let start = time::micros();
            while self.library.state() == State::Reading && time::micros() < start + PIECE_US {
                if let Err(e) = self.step() {
                    self.library.fail();
                    println!("games not read: {e:?}");
                }
            }
            self.longest = self.longest.max(time::micros() - start);
            if self.library.state() == State::Ready {
                let l = &self.library;
                println!(
                    "{} games and {} ROMs read in {} ms, longest piece {} us{}, {} damaged folders",
                    l.len(), l.roms().count(), (time::micros() - self.began) / 1000, self.longest, if l.is_full() { ", no room for more" } else { "" }, l.damaged(),
                );
            }
        }
        self.settle();
        None
    }

    /// How much room is left, at once if that is noted on the card. Then it is counted while nobody needs the card, for the next one who asks.
    pub fn free(&mut self, user: User) -> Answer<luneo_beam_home::Room> {
        let room = ready!(self.tree(user, |t| t.room_noted()))?;
        self.counts |= room.about;
        Poll::Ready(Ok(room))
    }

    /// Asks for something in the card's folders, for a piece of time. The same has to be asked again until there is an answer.
    pub fn tree<T>(&mut self, user: User, mut ask: impl FnMut(&mut Tree) -> luneo_beam_files::Answer<T, sd::Error>) -> Answer<T> {
        let now = time::micros();
        // One at a time has the card.
        let others = user != self.user.0;
        if !self.saves.is_empty() || others && self.user.0 != User::Count && now < self.user.1 + LEFT_US && self.tree.as_ref().is_some_and(|t| t.is_in_use()) {
            return Poll::Pending;
        }
        // Whoever has begun to change something is only late, if a turn took long. Half of it would be clusters that nobody has.
        let end = now + self.budget();
        if others && self.tree_of == sd::starts() && let Some(tree) = self.tree.as_mut().filter(|t| t.is_changing()) {
            loop {
                tree.go_on();
                if !tree.is_changing() {
                    // The answer waits for as long again.
                    self.user.1 = time::micros();
                    break;
                }
                if time::micros() >= end {
                    break;
                }
            }
            self.spent += time::micros() - now;
            return Poll::Pending;
        }
        // Somebody else at least begins, or never would beside one who always wants something.
        if self.is_spent() && !others {
            return Poll::Pending;
        }
        self.user = (user, now);
        let answer = self.ask_tree(self.budget(), &mut ask);
        self.spent += time::micros() - now;
        answer
    }

    fn ask_tree<T>(&mut self, budget: u64, ask: &mut dyn FnMut(&mut Tree) -> luneo_beam_files::Answer<T, sd::Error>) -> Answer<T> {
        let now = time::micros();
        loop {
            if self.tree.is_none() || self.tree_of != sd::starts() {
                let Ok(card) = Card::started() else { return Poll::Ready(Err(Fault::NoCard)) };
                match &mut self.tree {
                    Some(tree) => tree.renew(card),
                    None => self.tree = Some(Tree::new(card)),
                }
                self.tree_of = sd::starts();
            }
            let Some(tree) = &mut self.tree else { return Poll::Pending };
            tree.set_time(date::now(), date::zone());
            let done = match ask(tree) {
                Poll::Pending if time::micros() < now + budget => continue,
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Ok(done)) => Ok(done),
                Poll::Ready(Err(luneo_beam_files::Error::Fault(why))) => Err(why),
                Poll::Ready(Err(luneo_beam_files::Error::Card(e))) => {
                    println!("card: {e:?}");
                    self.faults += 1;
                    if self.faults < TRIES && Card::new().is_ok() {
                        return Poll::Pending;
                    }
                    (self.tree, self.faults) = (None, 0);
                    return Poll::Ready(Err(Fault::NoCard));
                }
            };
            self.faults = 0;
            return Poll::Ready(done);
        }
    }

    /// Call after `tree` has changed something at this path: others remember some of it.
    pub fn changed(&mut self, path: &str) {
        self.changed = Some(time::micros());
        // It remembers a part of the tables.
        self.files = None;
        let folder = path.trim_start_matches('/').split('/').next().unwrap_or("");
        if folder.eq_ignore_ascii_case("saves") {
            self.rooms.clear();
            self.states = self.states.wrapping_add(1);
        }
        // Whoever is just reading the list has lost the folder.
        self.old |= self.library.state() == State::Reading || ["games", "roms"].iter().any(|f| folder.eq_ignore_ascii_case(f));
    }

    /// The same after something that nobody remembers.
    pub fn settle_later(&mut self) {
        self.changed = Some(time::micros());
    }

    /// Grows whenever there are other states than before.
    pub fn states_number(&self) -> u32 {
        self.states
    }

    /// Whether files are being changed: whoever needs the card started anew waits, if it can.
    pub fn is_changing(&self) -> bool {
        self.tree.as_ref().is_some_and(|t| t.is_changing()) && time::micros() < self.user.1 + LEFT_US
    }

    /// Notes on the card how much is free, and reads the games again if some are new.
    fn settle(&mut self) {
        if self.counts && self.changed.is_none() && (self.user.0 == User::Count || !self.tree.as_ref().is_some_and(|t| t.is_in_use())) {
            let start = time::micros();
            if let Poll::Ready(done) = self.tree(User::Count, |t| t.room()) {
                self.counts = false;
                match done {
                    Ok(room) => println!("card: {} KB free of {} KB", room.free >> 10, room.all >> 10),
                    Err(why) => println!("card: not counted: {why}"),
                }
                // It may not be what is noted.
                self.changed = Some(start);
            }
        }
        if self.changed.is_none_or(|at| time::micros() < at + SETTLED_US) || self.library.state() == State::Reading {
            return;
        }
        if core::mem::take(&mut self.old) && self.library.state() != State::New {
            self.read();
            return;
        }
        // One that has begun is ended, even if nobody knows any more what for: the card may have been started anew meanwhile, by the settings.
        let begun = self.user.0 == User::Tidy && self.tree.as_ref().is_some_and(|t| t.is_changing());
        if !begun && !self.tree.as_ref().is_some_and(|t| t.is_untidy()) || self.tree(User::Tidy, |t| t.tidy()).is_ready() {
            self.changed = None;
        }
    }

    fn files(&mut self) -> Result<&mut Files<Card>, GamesError> {
        if self.files.is_none() {
            use luneo_beam_games::Error::Card as NoCard;
            let files = match Files::new(Card::started().map_err(NoCard)?) {
                // Another card, that nobody has started yet.
                Err(NoCard(_)) => Files::new(Card::new().map_err(NoCard)?),
                files => files,
            };
            self.files = Some(files?);
        }
        Ok(self.files.as_mut().expect("just made"))
    }

    fn step(&mut self) -> Result<(), GamesError> {
        self.files()?;
        let Some(files) = &mut self.files else { return Ok(()) };
        let done = self.library.step(files);
        self.forget_after(done)
    }

    /// Reads on for a piece of time, into the same buffer every time. `Ok(true)`: the file is complete, in the first
    /// `load.len()` bytes. One file at a time; the list may be read meanwhile.
    pub fn load(&mut self, load: &mut Load, buffer: &mut [u8]) -> Result<bool, GamesError> {
        if !self.saves.is_empty() {
            return Ok(false);
        }
        let start = time::micros();
        let files = self.files()?;
        let mut done = Ok(false);
        while matches!(done, Ok(false)) && time::micros() < start + PIECE_US {
            done = load.step(files, buffer);
        }
        self.forget_after(done)
    }

    /// The next one who needs the card starts it again.
    fn forget_after<T>(&mut self, done: Result<T, GamesError>) -> Result<T, GamesError> {
        if let Err(luneo_beam_games::Error::Card(_)) = done {
            self.files = None;
        }
        done
    }
}

pub type GamesError = luneo_beam_games::Error<sd::Error>;
