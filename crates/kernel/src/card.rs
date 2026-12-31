//! Kernels on the SD card. An update goes next to the running kernel and is started once, by way of tryboot.txt, which
//! the firmware reads instead of config.txt after a restart with a flag. Only a kernel that works then puts itself
//! into config.txt, in one write of a single sector. Until then every other start brings the old one back.

use crate::{date, global::Global, nas::{self, At, Nets}, println, restart, seat, sd::{self, Card, Stream}, sticks::{self, Medium, Sticks, Trouble}, time};
use alloc::{collections::VecDeque, format, rc::Rc, string::String, sync::Arc, vec, vec::Vec};
use core::cell::Cell;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use core::task::{Poll, ready};
use luneo_beam_emu::{System, answer::MOST_STATE};
use luneo_beam_files::LOST;
use luneo_beam_games::{Files, Library, Load, State, Stored};
use luneo_beam_files::wait;
use luneo_beam_home::{Answer, Fault, Kept, Kind, MOST_KEPT, Make, places};
use luneo_beam_menu::{FILE_LEN, Settings};
use luneo_beam_proto as proto;
use luneo_beam_saves::{BLOCK, Check, HEAD, Room, Run, head};
use embedded_sdmmc::{Block, BlockDevice, BlockIdx, Mode, ShortFileName, TimeSource, Timestamp, VolumeIdx, VolumeManager};
use luneo_beam_storage::home::{self, Home, Mark, Moved};
use luneo_beam_signal::output::Output;
use luneo_beam_update::{MAX_CONFIG, Update, config};

const CONFIG: &str = if cfg!(feature = "seat-test") { "SEATTEST.TXT" } else { "CONFIG.TXT" };
const TRIAL: &str = "TRYBOOT.TXT";
/// Those in the old place are newer than the ones in the new: they are to be written there.
static SETTINGS_ARE_OLD: AtomicBool = AtomicBool::new(false);
/// The public key that updates have to be signed with. The owner of the card may put another one there.
const KEY: &str = "UPDATE.PUB";
/// A new kernel until all of it is on the card.
const NEW_KERNEL: &str = "KERNEL.NEW";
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
    /// The disk at USB had it, and then no more.
    Loses,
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
    let done = f(&root);
    seat::store().map_err(Error::Card)?;
    done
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
    file.write(data)?;
    file.close()?;
    verify(root, name, data)?;
    restart::watchdog();
    Ok(())
}

/// Writes a kernel into the unused place. It gets its name when the card has given all of it back.
fn write_kernel(name: &str, data: &[u8]) -> Result<(), Error> {
    // As the firmware finds it in any case: in capitals there is no long name.
    let name = name.to_ascii_uppercase();
    let mut faults = 0;
    loop {
        // Each one starts the card, which forgets what was read and ends what others write.
        return match luneo_beam_files::exchange(|| Card::new().map(Medium::Card).map_err(Trouble::Card), restart::watchdog, (date::now(), date::zone()), NEW_KERNEL, &name, data) {
            Ok(true) => Ok(()),
            Ok(false) => Err(Error::Verify),
            Err(luneo_beam_files::Error::Fault(why)) => Err(Error::Fault(why)),
            Err(luneo_beam_files::Error::Card(why)) => {
                println!("card: {why}");
                faults += 1;
                if faults < TRIES {
                    continue;
                }
                match why {
                    Trouble::Card(why) => Err(Error::Card(why)),
                    Trouble::Stick(_) => Err(Error::Verify),
                }
            }
        };
    }
}

/// Writes the kernel into the unused place and a tryboot.txt that starts it.
pub fn install(update: &Update) -> Result<(), Error> {
    let (other, start, trial, len) = with_card(|root| {
        let current = Config::read(root, CONFIG)?;
        let other = 1 - config::kernel(current.text()).ok_or(Error::Config)?;
        let from = if update.config.is_empty() { current.text() } else { update.config };
        let start = update.start.and_then(|i| proto::Mode::PRESETS.get(i as usize)).map(|(name, _)| *name);
        let mut trial = [0; MAX_CONFIG];
        let len = config::make(from, other, update.build, start, &mut trial).ok_or(Error::Config)?;
        Ok((other, start, trial, len))
    })?;
    let before = seat::is_usb().then(|| needed(1 - other)).transpose()?;
    write_kernel(config::KERNELS[other], update.kernel)?;
    with_card(|root| replace(root, TRIAL, &trial[..len]))?;
    if let Some(before) = before {
        keeps(&[(config::KERNELS[other], update.kernel), (TRIAL, &trial[..len])], 1 - other, before)?;
    }
    if start.is_none() {
        return Ok(());
    }
    with_files(|files| {
        let (mut settings, has_old) = read_settings(files)?;
        // The newer word counts, and the one in our own file would win.
        if settings.start.take().is_none() {
            return Ok(());
        }
        settings.number = settings.number.wrapping_add(1);
        write_settings(files, &settings, has_old)
    })
}

/// Name, length and sum of a file.
type Sum = (ShortFileName, u32, u64);

/// What else the next start needs, with this kernel.
fn needed(kernel: usize) -> Result<Vec<Sum>, Error> {
    with_card(|root| {
        let mut sums = Vec::new();
        root.iterate_dir(|e| {
            let name = format!("{}", e.name);
            let ours = [CONFIG, config::KERNELS[kernel]].iter().any(|n| n.eq_ignore_ascii_case(&name));
            if !e.attributes.is_directory() && !e.attributes.is_volume() && (ours || matches!(e.name.extension(), b"ELF" | b"DAT" | b"DTB")) {
                sums.push((e.name.clone(), e.size, 0xcbf2_9ce4_8422_2325));
            }
            core::ops::ControlFlow::Continue(())
        })?;
        for (name, _, sum) in &mut sums {
            let file = root.open_file_in_dir(&*name, Mode::ReadOnly)?;
            let mut block = [0; 512];
            while !file.is_eof() {
                let n = file.read(&mut block)?;
                *sum = block[..n].iter().fold(*sum, |a, b| (a ^ *b as u64).wrapping_mul(0x100_0000_01b3));
            }
            restart::watchdog();
        }
        Ok(sums)
    })
}

/// Whether the disk that Beam was started from has these files, and still what the next start needs as well: asked again after a while and not
/// from our memory. With the power some lose a whole piece of what they had in hand, which may be anybody's.
fn keeps(files: &[(&str, &[u8])], kernel: usize, before: Vec<Sum>) -> Result<(), Error> {
    let begun = time::micros();
    seat::doubt().map_err(Error::Card)?;
    for (name, data) in files {
        match with_card(|root| verify(root, name, data)) {
            Err(Error::Verify) => {
                println!("start disk: {name} isn't what was written");
                return Err(Error::Loses);
            }
            done => done?,
        }
        restart::watchdog();
    }
    if needed(kernel)? != before {
        println!("start disk: what it starts from has changed");
        return Err(Error::Loses);
    }
    println!("start disk: read again, {} ms", (time::micros() - begun) / 1000);
    Ok(())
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

/// Whether the processor is to run faster than usual, and whether that is all that is on trial. `None`: nobody but the one who wrote the file changes it.
pub fn clock(trial: bool) -> Option<(bool, bool)> {
    with_card(|root| {
        let current = Config::read(root, CONFIG)?;
        if !trial {
            return Ok((!config::is_by_hand(current.text())).then(|| (config::is_fast(current.text()), false)));
        }
        let tried = Config::read(root, TRIAL)?;
        let same = config::kernel(tried.text()) == config::kernel(current.text());
        Ok((!config::is_by_hand(tried.text())).then(|| (config::is_fast(tried.text()), same)))
    })
    .ok()
    .flatten()
}

/// Whether what is on trial is another kernel than the one that the card starts, and not only another clock or output.
pub fn is_another() -> bool {
    with_card(|root| Ok(config::kernel(Config::read(root, TRIAL)?.text()) != config::kernel(Config::read(root, CONFIG)?.text()))).unwrap_or(false)
}

/// Makes this one of `config::FASTER`, or the usual clock, the one for the next trial.
pub fn set_clock(faster: Option<usize>) -> Result<(), Error> {
    with_card(|root| {
        let current = Config::read(root, CONFIG)?;
        let mut trial = [0; MAX_CONFIG];
        let len = config::with_clock(current.text(), faster, &mut trial).ok_or(Error::Config)?;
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

/// The same for Beam's own files, with the writer that everything else on the card has: the other one takes a card's name for a folder with that name.
fn with_files<T>(f: impl FnOnce(&mut Tree) -> Result<T, luneo_beam_files::Error<Trouble>>) -> Result<T, Error> {
    let mut files = Tree::new(Card::new().map(Medium::Card).map_err(Error::Card)?);
    files.set_time(date::now(), date::zone());
    let done = f(&mut files);
    seat::store().map_err(Error::Card)?;
    done.map_err(|why| match why {
        luneo_beam_files::Error::Fault(why) => Error::Fault(why),
        luneo_beam_files::Error::Card(Trouble::Card(why)) => Error::Card(why),
        luneo_beam_files::Error::Card(Trouble::Stick(_)) => Error::Verify,
    })
}

/// What was set with the remote. New are they only on a card that was read and has none.
pub fn settings() -> Settings {
    with_files(read_settings).map(|(settings, _)| settings).unwrap_or_else(|why| {
        println!("settings not read: {why:?}");
        Settings::default()
    })
}

/// The address and the name that somebody has set. Whatever is wrong with it, the network gives an address then.
pub fn network() -> Kept {
    let read = with_files(|files| {
        let mut data = vec![0; MOST_KEPT];
        let n = wait(|| files.read(places::NETWORK, 0, &mut data))?;
        Ok(Kept::read(&String::from_utf8_lossy(&data[..n])))
    });
    read.unwrap_or_else(|why| {
        if !matches!(why, Error::Fault(Fault::NotFound)) {
            println!("net: {} not read: {why:?}", places::NETWORK);
        }
        Kept::default()
    })
}

/// All at once, 40 ms and more: only when the system ends. Else there is `Shelf::save_settings`.
pub fn save(settings: &Settings) -> Result<(), Error> {
    with_files(|files| {
        let (_, has_old) = read_settings(files)?;
        write_settings(files, settings, has_old)
    })
}

pub fn settings_are_old() -> bool {
    SETTINGS_ARE_OLD.load(Relaxed)
}

fn settings_are_here() {
    SETTINGS_ARE_OLD.store(false, Relaxed);
}

/// The newest ones, in `/system` or where an older kernel has written them, and whether there are any in the old place.
fn read_settings(files: &mut Tree) -> Result<(Settings, bool), luneo_beam_files::Error<Trouble>> {
    let mut read = |paths: [&str; 2]| {
        let (mut data, mut lens) = ([[0; FILE_LEN]; 2], [None; 2]);
        for ((path, data), len) in paths.iter().zip(&mut data).zip(&mut lens) {
            // Those of older kernels are shorter.
            *len = match wait(|| files.read(path, 0, data)) {
                Err(luneo_beam_files::Error::Fault(Fault::NotFound)) => None,
                // The other one is whole.
                Err(luneo_beam_files::Error::Fault(_)) => Some(0),
                done => Some(done?),
            };
        }
        let [a, b] = lens.map(|len| len.unwrap_or(0));
        Ok::<_, luneo_beam_files::Error<Trouble>>((Settings::newer([&data[0][..a], &data[1][..b]]), lens != [None; 2]))
    };
    let ((new, has_new), (old, has_old)) = (read(places::SETTINGS)?, read(places::OLD_SETTINGS)?);
    let is_old = Settings::is_newer(old.as_ref(), new.as_ref());
    SETTINGS_ARE_OLD.store(is_old, Relaxed);
    let settings = if is_old { old } else { new };
    let settings = settings.unwrap_or_else(|| {
        let mut settings = Settings::default();
        settings.is_new = !has_new && !has_old;
        settings
    });
    Ok((settings, has_old))
}

/// Also where an older kernel looks for them, as long as there are any, or no other place.
fn write_settings(files: &mut Tree, settings: &Settings, has_old: bool) -> Result<(), luneo_beam_files::Error<Trouble>> {
    let (file, data) = (settings.file(), settings.write());
    let has_system = match wait(|| files.find(places::SYSTEM)) {
        Err(luneo_beam_files::Error::Fault(Fault::NotFound)) => false,
        done => done.map(|_| true)?,
    };
    if has_system {
        wait(|| files.keep(places::SETTINGS[file], &data))?;
    }
    if has_old || !has_system {
        wait(|| files.keep(places::OLD_SETTINGS[file], &data))?;
    }
    wait(|| files.settle())?;
    if files.is_untidy() { wait(|| files.tidy()) } else { Ok(()) }
}

/// Makes the kernel on trial the one that always starts. Returns its build.
pub fn confirm() -> Result<u64, Error> {
    with_card(|root| {
        let trial = Config::read(root, TRIAL)?;
        config::kernel(trial.text()).ok_or(Error::Config)?;
        let build = config::build(trial.text());
        write_config(root, trial)?;
        Ok(build)
    })
}

/// The one that the firmware reads.
fn write_config(root: &Directory, mut config: Config) -> Result<(), Error> {
    let file = root.open_file_in_dir(CONFIG, Mode::ReadWriteAppend)?;
    // Never shorter, so that a single sector is all that has to change.
    let len = config.len.max(file.length() as usize);
    if len > MAX_CONFIG {
        return Err(Error::Config);
    }
    config.data[config.len..len].fill(b'\n');
    config.len = len;
    file.seek_from_start(0)?;
    file.write(config.text())?;
    file.close()?;
    verify(root, CONFIG, config.text())
}

/// The output and the mode to begin with, if there are lines for them. A kernel on trial has its own config. Words that nobody knows are none.
pub fn output(trial: bool) -> Result<(Option<Output>, Option<proto::Mode>), Error> {
    with_card(|root| {
        let config = Config::read(root, if trial { TRIAL } else { CONFIG })?;
        let (output, start) = (config::output(config.text()), config::start(config.text()));
        let said = (output.and_then(Output::from_name), start.and_then(proto::Mode::from_name));
        if output.is_some() != said.0.is_some() || start.is_some() != said.1.is_some() {
            println!("config.txt has an output or a mode that isn't known: {output:?}, {start:?}");
        }
        Ok(said)
    })
}

/// From the next start on; `None`: what is on the pins decides then.
pub fn set_output(output: Option<Output>) -> Result<(), Error> {
    with_card(|root| {
        let current = Config::read(root, CONFIG)?;
        let mut data = [0; MAX_CONFIG];
        let len = config::with_output(current.text(), output.map(Output::name), &mut data).ok_or(Error::Config)?;
        write_config(root, Config { data, len })
    })
}

/// Whether config.txt wants pictures from the network from the start.
pub fn receive(trial: bool) -> bool {
    with_card(|root| Ok(config::receive(Config::read(root, if trial { TRIAL } else { CONFIG })?.text()))).unwrap_or(false)
}

/// The name in the network that config.txt gives, if it does. `Err`: nobody can read it.
pub fn name(trial: bool) -> Result<Option<String>, Error> {
    with_card(|root| Ok(config::name(Config::read(root, if trial { TRIAL } else { CONFIG })?.text()).map(String::from)))
}

/// What runs here. Takes milliseconds.
pub fn make(origin: restart::Origin) -> Make {
    let started = match origin {
        restart::Origin::Ram => None,
        restart::Origin::Card => with_card(|root| Config::read(root, CONFIG)).ok(),
        restart::Origin::Trial => with_card(|root| Config::read(root, TRIAL)).ok(),
    };
    let text = started.as_ref().map(Config::text).unwrap_or_default();
    Make {
        codename: luneo_beam_intro::release().into(),
        built: Some(config::build(text)).filter(|b| *b > 0),
        kernel: config::kernel(text).map_or("", |k| config::KERNELS[k]).into(),
        on_trial: origin == restart::Origin::Trial,
        from_usb: crate::seat::is_usb(),
        board: crate::mailbox::property(crate::mailbox::BOARD_REVISION, [0]).map_or(0, |[board]| board),
    }
}

/// The build that always starts.
pub fn build() -> Result<u64, Error> {
    with_card(|root| Ok(config::build(Config::read(root, CONFIG)?.text())))
}

#[path = "card/apps.rs"]
pub mod apps;
#[path = "card/bring.rs"]
pub mod bring;
#[path = "card/home.rs"]
mod at_home;
#[path = "card/system.rs"]
mod system;
mod tidy;
pub use system::Written;

/// Reading for games goes on for this long in a turn of the main loop, and then for the block that has begun (0.3 ms): the
/// sound has 4 ms.
const PIECE_US: u64 = 1000;
/// For what is on a stick.
const STICK_US: u64 = 250;

/// The card counts as gone after this many faults in a row.
const TRIES: u32 = 3;
/// What somebody has begun with the card's folders is given up when nobody asks for it any more.
const LEFT_US: u64 = 200_000;
/// So much stays free on the card for what Beam itself has to write, states above all.
const LEFT_FREE: u64 = 16 << 20;
/// So long after the last change of the folders what follows from it is done.
const SETTLED_US: u64 = 1_000_000;
/// The same for a file that has grown by large pieces.
const BEHIND_US: u64 = 100_000;

/// All files and folders on the card or on a stick, with long names.
pub type Tree = luneo_beam_files::Files<Medium>;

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
    /// Those of the system.
    Settings,
    /// Beam's own files come to their folder.
    System,
    /// The states of the game that starts, or goes back to one of them.
    States,
    /// The firmware of the Bluetooth chip.
    Radio,
    /// Looks for games on sticks.
    Lists,
    /// Looks for Beam's home, and writes states there.
    Home,
    /// Looks at the apps that are files.
    Apps,
    /// The file that runs with the start.
    Start,
    /// Clears up with the start.
    Broom,
    /// Writes one that an update brings.
    Update,
    /// Reads the helper for https.
    Https,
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
    pub sticks: &'static Sticks,
    /// What is in the network.
    pub nets: Nets,
    /// Who had each of them last, by the number of its mount.
    stick_users: Vec<(u32, User, u64)>,
    lists: Lists,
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
    /// The last state that couldn't be written, and why.
    lost: Option<(String, Fault)>,
    /// Where files are for which there is room, as of which start of the card.
    rooms: Vec<(String, u32, Room)>,
    tree: Option<Tree>,
    /// Of the file that loads from the card: the block that was read last, or 0, or `LOST`. And of which start of the card that is.
    place: (Rc<Cell<u32>>, u32),
    /// The start of the card that it knows of.
    tree_of: u32,
    /// Which card that is.
    tree_on: u32,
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
    /// Where games, states and the like are.
    home: Home,
    /// Of this kernel: one that came over the network has a clock that runs since the one before.
    start: u64,
    /// Numbers of hard disks that were copied there.
    moved: Moved,
    /// Mounts whose mark was read, and what is read of the next one.
    looked: Vec<u32>,
    /// There was no disk at the start that Beam was started from.
    unseated: bool,
    look: Option<Look>,
    /// Files there that are as long as they are to be, by the mount; and the one that is made so long, with where it ends.
    long: Vec<(u32, String, usize)>,
    making: Option<(String, Step, u64)>,
    /// Folders of states that are made there: how many of a path are there.
    folders: u8,
    /// The apps that are files.
    pub apps: apps::Apps,
    /// Beam's own files.
    system: system::System,
    tidy: tidy::Tidy,
}

/// A stick that may be the home.
struct Look {
    /// 0: the one that Beam was started from.
    mount: u32,
    name: String,
    mark: Option<Mark>,
    /// Of `Moved::FILE`.
    data: Vec<u8>,
}

/// How far something is that is written beside the old one, which makes way when all of it is stored.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Write,
    Folders,
    Store,
    Replace,
    Last,
}

/// The games on sticks, for the list, and what else is there for apps.
#[derive(Default)]
struct Lists {
    /// Those that were read.
    done: Vec<u32>,
    now: Option<Scan>,
    /// Folders of the root by the stick, in small letters.
    homes: Vec<(u32, Vec<String>)>,
    /// When something has changed there.
    old: Option<u64>,
}

/// A folder with games on a stick.
#[derive(Default)]
struct Dir {
    path: String,
    /// What people see of it.
    label: String,
    /// Whose games are there, and its number in the library; the root and /games have none.
    games: Option<(System, usize)>,
}

struct Scan {
    mount: u32,
    /// Where its folders begin.
    root: String,
    todo: Vec<Dir>,
    /// What is still to be looked at in the folder that was read last, and that folder.
    found: vec::IntoIter<luneo_beam_files::Found>,
    at: Dir,
    games: usize,
    began: u64,
}

/// A saved state for the card, or its room.
struct Save {
    folder: &'static str,
    name: String,
    /// Whole blocks.
    data: Arc<Vec<u8>>,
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
    /// There is no other one like it: the old one stays until this one is whole. Always so on a disk.
    beside: bool,
    step: Step,
}

/// States that are read, a piece in every turn: a guest may have large ones.
pub struct Reading {
    folder: &'static str,
    /// Those that are still to be read, the next one last.
    names: Vec<String>,
    /// More than the first `HEAD` blocks of each.
    whole: bool,
    /// Of the next one, how long it gets, and once that is known whether it is damaged.
    data: Vec<u8>,
    len: usize,
    check: Option<Check>,
    found: Vec<Option<Vec<u8>>>,
}

impl Reading {
    pub fn new(folder: &'static str, names: impl IntoIterator<Item = String>, whole: bool) -> Self {
        let mut names: Vec<String> = names.into_iter().collect();
        names.reverse();
        Self { folder, names, whole, data: Vec::new(), len: HEAD * BLOCK, check: None, found: Vec::new() }
    }

    /// All of them in their order. What isn't there or damaged is `None`.
    pub fn poll(&mut self, shelf: &mut Shelf) -> Poll<Vec<Option<Vec<u8>>>> {
        let end = time::micros() + PIECE_US;
        while let Some(name) = self.names.last() {
            let path = room_path(self.folder, name);
            let there = ready!(self.read_on(&path, shelf));
            if let Some(there) = there {
                let data = core::mem::take(&mut self.data);
                self.found.push(there.then_some(data));
                (self.len, self.check) = (HEAD * BLOCK, None);
                self.names.pop();
            }
            if time::micros() > end && !self.names.is_empty() {
                return Poll::Pending;
            }
        }
        Poll::Ready(core::mem::take(&mut self.found))
    }

    /// The next piece of a file. `Some`: that was all, and whether it is good.
    fn read_on(&mut self, path: &str, shelf: &mut Shelf) -> Poll<Option<bool>> {
        let mut piece = [0; 16 << 10];
        let n = piece.len().min(self.len - self.data.len());
        let got = match ready!(shelf.at(User::States, path, |t, path| t.read(path, self.data.len() as u64, &mut piece[..n]))) {
            Ok(got) => got,
            Err(Fault::NotFound | Fault::NotAFolder | Fault::IsAFolder) => 0,
            Err(why) => {
                println!("{path}: {why}");
                0
            }
        };
        self.data.extend_from_slice(&piece[..got]);
        if let Some(check) = &mut self.check {
            check.add(&piece[..got]);
        }
        if got < n {
            // Those of old kernels end with the state, in the middle of a block.
            return Poll::Ready(Some(self.check.is_some_and(|c| c.is_whole())));
        }
        if self.data.len() < self.len {
            return Poll::Ready(None);
        }
        if let Some(check) = self.check {
            return Poll::Ready(Some(check.is_whole()));
        }
        let Some(head) = head(&self.data) else { return Poll::Ready(Some(false)) };
        if !self.whole {
            return Poll::Ready(Some(true));
        }
        if head.state == 0 || head.state > MOST_STATE {
            return Poll::Ready(Some(false));
        }
        (self.len, self.check) = (head.blocks() * BLOCK, Check::new(&self.data));
        self.data.reserve_exact(self.len - self.data.len());
        Poll::Ready(None)
    }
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
    pub unsafe fn new(sticks: &'static Sticks) -> Self {
        Self {
            sticks, nets: Nets::default(), stick_users: Vec::new(), lists: Lists::default(),
            // SAFETY: the caller calls once.
            library: unsafe { LIBRARY.get() },
            files: None, wanted: Cell::new(false), began: 0, longest: 0, saves: VecDeque::new(), lost: None, rooms: Vec::new(),
            tree: None, place: Default::default(), tree_of: 0, tree_on: 0, spent: 0, most: 0, careful: false, user: (User::Shell, 0), faults: 0, changed: None, old: false, states: 0, reserves: false, counts: false, tickets: (0, 0),
            home: Home::Unknown, start: time::micros(), moved: Moved::default(), looked: Vec::new(), unseated: false, look: None, long: Vec::new(), making: None, tidy: Default::default(), folders: 0, apps: Default::default(), system: Default::default(),
        }
    }

    pub fn library(&self) -> &Library {
        self.library
    }

    /// Reads the list from the card, from the next turn on.
    pub fn read(&self) {
        self.wanted.set(true);
    }

    /// Writes a state while everything goes on; `poll` tells when it is there. Its file gets `room` blocks at least, and is written where it is:
    /// for those that take turns. With 0 the old one stays until the new one is stored.
    pub fn save(&mut self, folder: &'static str, name: String, data: Arc<Vec<u8>>, room: usize, asked: Option<u8>) {
        // Only the newest counts, unless the older one has begun.
        self.saves.retain(|s| s.name != name || s.at > 0 || s.stream.is_some() || s.part.is_some());
        self.lost.take_if(|l| l.0 == name);
        let (beside, room) = (room == 0, room.max(data.len() / BLOCK));
        self.saves.push_back(Save { folder, name, data, at: 0, stream: None, tries: 0, began: time::micros(), asked, part: None, room, beside, step: Step::Write });
    }

    /// What became of the last state with this name.
    pub fn is_saved(&self, name: &str) -> Answer<()> {
        if self.saves.iter().any(|s| s.name == name) {
            return Poll::Pending;
        }
        Poll::Ready(self.lost.as_ref().filter(|l| l.0 == name).map_or(Ok(()), |l| Err(l.1.clone())))
    }

    /// The last state that couldn't be written, and why. It is forgotten.
    pub fn take_lost(&mut self) -> Option<(String, Fault)> {
        self.lost.take()
    }

    /// Writes whole blocks into a file beside the states, from block `first` on. What it returns is for `is_written`.
    pub fn write_part(&mut self, folder: &'static str, name: &str, blocks: usize, first: usize, data: Vec<u8>) -> u32 {
        self.tickets.0 = self.tickets.0.wrapping_add(1).max(1);
        let part = Some(Part { first, ticket: self.tickets.0 });
        self.saves.push_back(Save { folder, name: name.into(), data: Arc::new(data), at: 0, stream: None, tries: 0, began: time::micros(), asked: None, part, room: blocks, beside: false, step: Step::Write });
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
        if self.home.is_disk() {
            // In the order in which it was asked for.
            if self.is_writing() {
                return Poll::Pending;
            }
            let got = ready!(self.at(User::Home, &room_path(folder, name), |t, p| t.read(p, (first * BLOCK) as u64, data)))?;
            return Poll::Ready(if got < BLOCK { Err(Fault::NoCard) } else { Ok(got / BLOCK) });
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

    /// Waits until all states are written, for a second at most.
    fn finish(&mut self) {
        // A stick needs turns of the main loop: whoever ends something waits for `is_writing` before.
        if self.home.is_disk() {
            return;
        }
        let end = time::micros() + 1_000_000;
        while !self.saves.is_empty() && time::micros() < end {
            // No turn of the main loop ends here.
            self.spent = 0;
            self.write();
        }
    }

    /// A state is on its way to the card, or waits for that: nobody else may use it.
    pub fn is_writing(&self) -> bool {
        !self.saves.is_empty()
    }

    /// What follows from what was written is done now, on the card and on all disks: before those are told to stop. False while something is left.
    pub fn is_tidy(&mut self) -> bool {
        let sticks = self.sticks.is_tidy();
        let is_left = self.tree.as_ref().is_some_and(|t| t.is_untidy() || t.is_tidying());
        (!is_left || self.tree(User::Tidy, |t| t.tidy()).is_ready()) && sticks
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
        seat::park();
    }

    fn known(&self, name: &str, blocks: usize) -> Option<&Room> {
        self.rooms.iter().find(|(n, start, room)| n == name && *start == sd::starts() && room.blocks() >= blocks).map(|(.., room)| room)
    }

    /// Finds or makes room for a file, a piece in every turn: how many blocks it has. The same has to be asked again until there is an answer.
    pub fn room(&mut self, folder: &'static str, name: &str, blocks: usize) -> Answer<usize> {
        if self.home.is_disk() {
            return self.room_at_home(folder, name, blocks);
        }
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
        match self.home {
            Home::Here(..) | Home::Gone(_) => return self.write_beside(),
            Home::Wanted(_) => return None,
            Home::Unknown | Home::Card | Home::Missed(..) => {}
        }
        if self.saves.front().is_some_and(|s| s.beside) {
            return self.write_beside();
        }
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
                match (&e, save.part) {
                    (_, Some(part)) => self.tickets.1 = part.ticket,
                    (Error::Fault(why), None) => self.lost = Some((save.name.clone(), why.clone())),
                    (_, None) => self.lost = Some((save.name.clone(), Fault::Other("the card can't be written".into()))),
                }
                Err(e)
            }
        };
        Some((save.asked, result))
    }

    /// Call in every turn of the main loop. `Some`: a state that a person saved is written, or not.
    pub fn poll(&mut self) -> Option<(u8, Result<(), Error>)> {
        // Before a game has sound turns may be longer.
        let spent = core::mem::take(&mut self.spent);
        if self.careful {
            self.most = self.most.max(spent);
        }
        self.poll_system();
        self.poll_home();
        self.poll_tidy();
        // One at a time has the card.
        if !self.saves.is_empty() {
            let now = time::micros();
            let before = self.spent;
            let written = self.write();
            self.spent = before + time::micros() - now;
            let (asked, result) = written?;
            return Some((asked?, result));
        }
        if self.home.is_known() && self.wanted.take() {
            (self.began, self.longest) = (time::micros(), 0);
            if self.home.is_disk() {
                self.library.read_elsewhere();
                self.lists = Lists::default();
            } else {
                self.library.read();
            }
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
        #[cfg(feature = "test-keys")]
        self.be_late();
        self.settle();
        self.poll_apps();
        self.poll_sticks();
        None
    }

    #[cfg(feature = "test-keys")]
    fn be_late(&self) {
        let end = time::micros() + u64::from(LATE.load(core::sync::atomic::Ordering::Relaxed)) * 1000;
        if self.tree.as_ref().is_some_and(|t| t.is_changing()) || self.sticks.mounts.borrow().iter().any(|m| m.files.is_changing()) {
            while time::micros() < end {}
        }
    }

    /// Whether it is built in, or there is a file with it.
    pub fn has_app(&self, system: System) -> bool {
        system.is_built_in() || self.apps.has(system.folder())
    }

    /// How much room is left, at once if that is noted on the card. Then it is counted while nobody needs the card, for the next one who asks.
    pub fn free(&mut self, user: User) -> Answer<luneo_beam_home::Room> {
        let room = ready!(self.tree(user, |t| t.room_noted()))?;
        self.counts |= room.about;
        Poll::Ready(Ok(room))
    }

    /// Whether an app or a program may write so many bytes there. Whoever writes and writes gets no further than this: Beam has something to
    /// write, too. A disk that isn't counted yet takes too long to ask.
    pub fn leaves_room(&mut self, user: User, path: &str, len: usize) -> Answer<()> {
        if self.volume(path) == 0 && ready!(self.free(user))?.free < LEFT_FREE + len as u64 {
            return Poll::Ready(Err(Fault::Full));
        }
        Poll::Ready(Ok(()))
    }

    /// The card's file system, once something was read there.
    pub fn kind(&self) -> &'static str {
        self.tree.as_ref().and_then(|t| t.kind()).unwrap_or_default()
    }

    /// Asks for something in the card's folders, for a piece of time. The same has to be asked again until there is an answer.
    pub fn tree<T>(&mut self, user: User, mut ask: impl FnMut(&mut Tree) -> luneo_beam_files::Answer<T, Trouble>) -> Answer<T> {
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
                if sd::take_waits() || time::micros() >= end {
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

    fn ask_tree<T>(&mut self, budget: u64, ask: &mut dyn FnMut(&mut Tree) -> luneo_beam_files::Answer<T, Trouble>) -> Answer<T> {
        let now = time::micros();
        loop {
            if self.tree.is_none() || self.tree_of != sd::starts() {
                let Ok(card) = Card::started().map(Medium::Card) else { return Poll::Ready(Err(Fault::NoCard)) };
                match &mut self.tree {
                    Some(tree) => tree.renew(card, self.tree_on == sd::cards()),
                    None => self.tree.insert(Tree::new(card)).watch(self.place.0.clone()),
                }
                (self.tree_of, self.tree_on) = (sd::starts(), sd::cards());
            }
            let Some(tree) = &mut self.tree else { return Poll::Pending };
            tree.set_time(date::now(), date::zone());
            sd::take_waits();
            let done = match ask(tree) {
                Poll::Pending if !sd::take_waits() && time::micros() < now + budget => continue,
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

    /// Like `tree` for a path, which may also be one on a stick or in the network: `ask` gets the path that it has there.
    pub fn at<T>(&mut self, user: User, path: &str, mut ask: impl FnMut(&mut At, &str) -> luneo_beam_files::Answer<T, Trouble>) -> Answer<T> {
        let path = &*ready!(self.resolve(path))?;
        if let Some((name, rest)) = nas::split(path) {
            return self.nets.at(user as u32, name, rest, &mut ask);
        }
        let Some((name, rest)) = sticks::split(path) else { return self.tree(user, |t| ask(&mut At::Disk(t), path)) };
        let rest = alloc::format!("/{rest}");
        let Some(i) = self.sticks.find(name) else {
            let was = !name.is_empty() && self.sticks.was_there(name);
            return Poll::Ready(Err(if was { Fault::Other("this stick isn't there any more".into()) } else { Fault::NotFound }));
        };
        self.stick(user, i, &mut |t| ask(&mut At::Disk(t), &rest))
    }

    // Of what is asked most there is only one in the kernel each, not one for everybody who asks.

    #[inline(never)]
    pub fn find(&mut self, user: User, path: &str) -> Answer<luneo_beam_files::Found> {
        self.at(user, path, |t, p| t.find(p))
    }

    #[inline(never)]
    pub fn list(&mut self, user: User, path: &str) -> Answer<Vec<luneo_beam_files::Found>> {
        self.at(user, path, |t, p| t.list(p))
    }

    /// Asks for something on a stick, which never keeps the turn waiting: what isn't there yet comes in a later one.
    fn stick<T>(&mut self, user: User, i: usize, ask: &mut dyn FnMut(&mut Tree) -> luneo_beam_files::Answer<T, Trouble>) -> Answer<T> {
        let now = time::micros();
        // The next command goes to the device in another turn: it shouldn't wait for long.
        let end = now + self.budget().min(STICK_US);
        let mounts = &mut *self.sticks.mounts.borrow_mut();
        let Some(mount) = mounts.get_mut(i) else { return Poll::Ready(Err(Fault::NotFound)) };
        let users = &mut self.stick_users;
        let at = users.iter().position(|u| u.0 == mount.mount).unwrap_or(users.len());
        if at == users.len() {
            users.push((mount.mount, user, 0));
        }
        let last = &mut users[at];
        // The same rules as with the card: see `tree`.
        let others = user != last.1;
        if others && now < last.2 + LEFT_US && mount.files.is_in_use() {
            return Poll::Pending;
        }
        if self.careful && self.spent >= PIECE_US && !others {
            return Poll::Pending;
        }
        mount.files.set_time(date::now(), date::zone());
        let answer = loop {
            mount.disk.take_waits();
            if others && mount.files.is_changing() {
                mount.files.go_on();
                if !mount.files.is_changing() {
                    last.2 = time::micros();
                    break Poll::Pending;
                }
            } else {
                (last.1, last.2) = (user, now);
                if let Poll::Ready(done) = ask(&mut mount.files) {
                    break Poll::Ready(done.map_err(|e| match e {
                        luneo_beam_files::Error::Fault(Fault::Full) => Fault::Other("the stick is full".into()),
                        luneo_beam_files::Error::Fault(why) => why,
                        luneo_beam_files::Error::Card(why) => Fault::Other(alloc::format!("/usb/{}: {why}", mount.name)),
                    }));
                }
            }
            if mount.disk.take_waits() || time::micros() >= end {
                break Poll::Pending;
            }
        };
        self.spent += time::micros() - now;
        answer
    }

    /// Whether everything that was written there is stored for good. On the card it is when it is written.
    pub fn settled(&mut self, user: User, path: &str) -> Answer<()> {
        let path = &*ready!(self.resolve(path))?;
        if nas::split(path).is_some_and(|(name, _)| !name.is_empty()) {
            return self.at(user, path, |t, p| t.settle(p));
        }
        let Some((name, _)) = sticks::split(path).filter(|(name, _)| !name.is_empty()) else {
            // What the card has taken it has stored.
            if self.tree.as_ref().is_some_and(|t| t.is_behind() || t.is_settling()) {
                ready!(self.tree(user, |t| t.settle()))?;
            }
            return match sd::is_stored() {
                Ok(true) => Poll::Ready(Ok(())),
                Ok(false) => Poll::Pending,
                Err(_) => Poll::Ready(Err(Fault::NoCard)),
            };
        };
        // The folder knows of all of it.
        ready!(self.at(user, path, |t, p| t.settle(p)))?;
        match self.sticks.is_stored(name) {
            Ok(true) => Poll::Ready(Ok(())),
            Ok(false) => Poll::Pending,
            Err(why) => Poll::Ready(Err(Fault::Other(alloc::format!("/{}/{name}: {why}", sticks::USB)))),
        }
    }

    /// Of a path: 0 for the card, else the number that its stick or share has as long as it is there.
    pub fn volume(&self, path: &str) -> u32 {
        if let Some((name, _)) = nas::split(path) {
            return self.nets.number(name).unwrap_or(u32::MAX);
        }
        let find = |(name, _): (&str, &str)| self.sticks.find(name).map(|i| self.sticks.mounts.borrow()[i].mount);
        match self.resolve(path) {
            Poll::Ready(Ok(path)) => sticks::split(&path).map_or(0, |parts| find(parts).unwrap_or(u32::MAX)),
            _ => u32::MAX,
        }
    }

    /// 0 for the card, else what a stick or share is known by at any time, also the one that Beam was started from.
    pub fn identity(&self, path: &str) -> u64 {
        if let Some((name, _)) = nas::split(path) {
            return self.nets.identity(name).unwrap_or(u64::MAX);
        }
        let find = |(name, _): (&str, &str)| self.sticks.find(name).map(|i| self.sticks.mounts.borrow()[i].identity);
        match self.resolve(path) {
            Poll::Ready(Ok(path)) => sticks::split(&path).map_or_else(seat::identity, |parts| find(parts).unwrap_or(u64::MAX)),
            _ => u64::MAX,
        }
    }

    /// The number of the image of a hard disk at this path. A copy in the home has that of the original, and so its states and its journal.
    pub fn whose(&self, found: &luneo_beam_files::Found, path: &str) -> u64 {
        let number = crate::play::whose(found, self.identity(path));
        // `moved` is empty on a card.
        if self.home.mount().unwrap_or(0) == self.volume(path) { self.moved.number(number) } else { number }
    }

    /// Where the folders of a volume begin: "" for the home, "/usb/NAME" for a stick, "/net/NAME".
    pub fn root(&self, volume: u32) -> Option<String> {
        if volume == 0 {
            return Some(if self.home.is_disk() { alloc::format!("/{}", home::CARD) } else { String::new() });
        }
        if self.home.mount() == Some(volume) {
            return Some(String::new());
        }
        self.sticks.mounts.borrow().iter().find(|m| m.mount == volume).map(|m| alloc::format!("/{}/{}", sticks::USB, m.name)).or_else(|| self.nets.root(volume))
    }

    /// Folders with this name in the root of a stick or share, as paths.
    pub fn homes(&self, home: &str) -> Vec<String> {
        let has = |h: &&(u32, Vec<String>)| h.1.iter().any(|n| n.eq_ignore_ascii_case(home));
        self.lists.homes.iter().filter(|h| self.home.mount() != Some(h.0)).filter(has).filter_map(|h| Some(alloc::format!("{}/{home}", self.root(h.0)?))).collect()
    }

    /// Goes on with what somebody has begun on a stick and doesn't ask for any more, and with the games there.
    fn poll_sticks(&mut self) {
        let now = time::micros();
        self.stick_users.retain(|u| self.sticks.mounts.borrow().iter().any(|m| m.mount == u.0));
        for m in self.sticks.mounts.borrow_mut().iter_mut().filter(|m| m.files.is_changing() && !m.files.is_tidying()) {
            if let Some(user) = self.stick_users.iter_mut().find(|u| u.0 == m.mount && now > u.2 + LEFT_US) {
                m.files.go_on();
                if !m.files.is_changing() {
                    // The answer waits for as long again.
                    user.2 = time::micros();
                }
            }
        }
        // A folder with thousands of games takes a turn of some ms: not while somebody plays.
        if self.careful {
            return;
        }
        if self.library.state() != State::Ready {
            (self.lists.now, self.lists.old) = (None, None);
            self.lists.done.clear();
            return;
        }
        let mut there: Vec<(u32, String)> = self.sticks.mounts.borrow().iter().map(|m| (m.mount, alloc::format!("/{}/{}", sticks::USB, m.name))).collect();
        // One that sleeps still has its games, but isn't woken for them.
        there.extend(self.nets.numbers(false));
        let is_there = |mount: u32| there.iter().any(|t| t.0 == mount);
        if self.lists.old.is_some_and(|at| now > at + SETTLED_US) || !self.lists.done.iter().all(|m| is_there(*m)) || self.lists.now.as_ref().is_some_and(|s| !is_there(s.mount)) {
            self.library.drop_sticks();
            self.library.more = self.home.mount().is_some();
            self.lists = Lists::default();
        }
        if self.lists.now.is_none() {
            let up: Vec<u32> = self.nets.numbers(true).map(|n| n.0).collect();
            let can = |t: &(u32, String)| !self.lists.done.contains(&t.0) && (nas::split(&t.1).is_none() || up.contains(&t.0));
            let Some((mount, root)) = there.into_iter().find(can) else { return };
            // Those of the home are simply there, as the card's are else.
            let label = if self.home.mount() == Some(mount) { String::new() } else { root.rsplit('/').next().unwrap_or_default().into() };
            let todo = vec![Dir { path: "/games".into(), label, games: None }, Dir { path: "/".into(), ..Dir::default() }];
            self.lists.now = Some(Scan { mount, root, todo, found: Vec::new().into_iter(), at: Dir::default(), games: 0, began: now });
        }
        let Some(mut scan) = self.lists.now.take() else { return };
        while time::micros() < now + PIECE_US {
            match self.scan(&mut scan) {
                Poll::Pending => break,
                Poll::Ready(false) => {}
                Poll::Ready(true) => {
                    println!("{}: {} files of games found in {} ms", scan.root, scan.games, (time::micros() - scan.began) / 1000);
                    self.lists.done.push(scan.mount);
                    self.library.more &= self.home.mount().is_some_and(|m| m != scan.mount);
                    return;
                }
            }
        }
        self.lists.now = Some(scan);
    }

    /// One file, or the next folder. True: that was all.
    fn scan(&mut self, scan: &mut Scan) -> Poll<bool> {
        if let Some(found) = scan.found.next() {
            let Dir { path, label, games } = &scan.at;
            let is_folder = found.entry.kind == Kind::Folder;
            let name = &found.entry.name;
            let next = alloc::format!("{path}/{name}");
            if path == "/" {
                if is_folder {
                    match self.lists.homes.iter_mut().find(|h| h.0 == scan.mount) {
                        Some(home) => home.1.push(name.to_lowercase()),
                        None => self.lists.homes.push((scan.mount, vec![name.to_lowercase()])),
                    }
                }
            } else if is_folder {
                let (system, label) = match games {
                    None => (System::ALL.iter().copied().find(|s| s.folder().eq_ignore_ascii_case(name)), label.clone()),
                    Some((system, _)) => (Some(*system), if label.is_empty() { name.clone() } else { alloc::format!("{label}/{name}") }),
                };
                // Longer or more than anybody has: a damaged stick. One that is in itself is known already.
                if let Some(system) = system.filter(|_| next.len() < 500 && scan.todo.len() < 1000)
                    && let Some(folder) = self.library.add_stick_folder(&label, scan.mount, found.cluster, system)
                {
                    scan.todo.push(Dir { path: next, label, games: Some((system, folder)) });
                }
            } else if let Some((_, folder)) = games {
                scan.games += 1;
                self.library.add_stick_file(*folder, name, Stored::new(found.cluster, found.size()).on(scan.mount));
            }
            return Poll::Ready(false);
        }
        let Some(Dir { path, .. }) = scan.todo.last() else { return Poll::Ready(true) };
        let full = alloc::format!("{}{path}", scan.root);
        let list = ready!(self.list(User::Lists, &full)).unwrap_or_default();
        scan.at = scan.todo.pop().unwrap_or_default();
        scan.found = list.into_iter();
        Poll::Ready(false)
    }

    /// Call after `tree` has changed something at this path: others remember some of it.
    pub fn changed(&mut self, path: &str) {
        let Poll::Ready(Ok(path)) = self.resolve(path) else { return };
        let path = &*path;
        if self.has_apps(path) {
            self.apps.forget();
        }
        if let Some((name, rest)) = sticks::split(path)
            && self.home.is_on(name)
            && rest.split('/').next().is_some_and(|f| f.eq_ignore_ascii_case("saves"))
        {
            self.long.clear();
            self.states = self.states.wrapping_add(1);
        }
        if let Some((_, rest)) = nas::outside(path) {
            if !rest.contains('/') || rest.split('/').next().is_some_and(|f| f.eq_ignore_ascii_case("games")) {
                self.lists.old = Some(time::micros());
            }
            return;
        }
        self.changed = Some(time::micros());
        if places::is_followed(path) {
            self.system_changed();
        }
        if let Some(files) = &mut self.files {
            files.others_wrote();
        }
        // It is gone now, and whoever looks for it from its beginning finds that out.
        if self.place.0.get() == LOST {
            self.place.0.set(0);
        }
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
        // Nobody writes on: the end of a file shouldn't be only in memory for long, and whoever reads the folders past that knows nothing of it.
        if self.tree.as_ref().is_some_and(|t| t.is_behind() && !t.is_busy()) && self.changed.is_none_or(|at| time::micros() > at + BEHIND_US)
            || self.user.0 == User::Tidy && self.tree.as_ref().is_some_and(|t| t.is_settling())
        {
            let _ = self.tree(User::Tidy, |t| t.settle());
            return;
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
            let no_card = |e| of_card(NoCard(e));
            let files = match Files::new(Card::started().map_err(no_card)?) {
                // Another card, that nobody has started yet.
                Err(NoCard(_)) => Files::new(Card::new().map_err(no_card)?),
                files => files,
            };
            self.files = Some(files.map_err(of_card)?);
        }
        Ok(self.files.as_mut().expect("just made"))
    }

    fn step(&mut self) -> Result<(), GamesError> {
        self.files()?;
        let Some(files) = &mut self.files else { return Ok(()) };
        let done = self.library.step(files).map_err(of_card);
        self.forget_after(done)
    }

    /// Reads on for a piece of time, into the same buffer every time. `Ok(true)`: the file is complete, in the first
    /// `load.len()` bytes. One file at a time; the list may be read meanwhile.
    pub fn load(&mut self, load: &mut Load, buffer: &mut [u8]) -> Result<bool, GamesError> {
        if load.stored().volume != 0 {
            return self.load_from_stick(load, buffer);
        }
        if !self.saves.is_empty() {
            return Ok(false);
        }
        #[cfg(feature = "test-keys")]
        if RESTLESS.load(core::sync::atomic::Ordering::Relaxed) > 0 {
            RESTLESS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            self.changed("/restless");
        }
        let start = time::micros();
        // Until the change that takes the place away is done, some of it still looks as before: no place is good for longer than now.
        let is_lost = self.place.0.get() == LOST && load.got() > 0;
        let is_there = ![0, LOST].contains(&self.place.0.get()) && self.place.1 == sd::starts();
        let files = self.files()?;
        if !is_there {
            files.lose_place();
        }
        // At least one, however long the beginning took.
        let done = loop {
            let done = load.step(files, buffer).map_err(of_card);
            if !matches!(done, Ok(false)) || time::micros() >= start + PIECE_US {
                break done;
            }
        };
        let last = if done.is_ok() { files.last_block() } else { 0 };
        if !is_lost {
            self.place.0.set(last);
        }
        self.place.1 = sd::starts();
        self.forget_after(done)
    }

    fn load_from_stick(&mut self, load: &mut Load, buffer: &mut [u8]) -> Result<bool, GamesError> {
        const LARGE: usize = 64 << 10;
        let (stored, got) = (load.stored(), load.got() as u64);
        let rest = load.rest(buffer).ok_or(GamesError::TooLarge)?;
        if rest.is_empty() {
            return Ok(true);
        }
        let n = rest.len().min(LARGE);
        if self.nets.root(stored.volume).is_some() {
            return match self.nets.contents(User::Play as u32, stored.volume, stored.cluster, got, &mut rest[..n]) {
                Poll::Pending => Ok(false),
                Poll::Ready(Ok(0)) => Err(GamesError::Damaged),
                Poll::Ready(Ok(n)) => Ok(load.add(n)),
                Poll::Ready(Err(why)) => {
                    println!("{why}");
                    Err(GamesError::Card(Trouble::Stick(luneo_beam_storage::Error::Read)))
                }
            };
        }
        let there = self.sticks.mounts.borrow().iter().position(|m| m.mount == stored.volume);
        let i = there.ok_or(GamesError::Card(Trouble::Stick(luneo_beam_storage::Error::Gone)))?;
        match self.stick(User::Play, i, &mut |t| t.contents(stored.cluster, stored.size.into(), got, &mut rest[..n])) {
            Poll::Pending => Ok(false),
            Poll::Ready(Ok(0)) => Err(GamesError::Damaged),
            Poll::Ready(Ok(n)) => Ok(load.add(n)),
            Poll::Ready(Err(why)) => {
                println!("{why}");
                Err(GamesError::Card(Trouble::Stick(luneo_beam_storage::Error::Read)))
            }
        }
    }

    /// The next one who needs the card starts it again.
    fn forget_after<T>(&mut self, done: Result<T, GamesError>) -> Result<T, GamesError> {
        if let Err(GamesError::Card(Trouble::Card(_))) = done {
            self.files = None;
        }
        done
    }
}

/// For tests, if it isn't 0: something else on the card changes before every piece that is loaded, and this grows.
#[cfg(feature = "test-keys")]
pub static RESTLESS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// For tests: a turn that begins while a stick or the card changes takes so many ms longer.
#[cfg(feature = "test-keys")]
pub static LATE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

pub type GamesError = luneo_beam_games::Error<Trouble>;

fn of_card(e: luneo_beam_games::Error<sd::Error>) -> GamesError {
    match e {
        luneo_beam_games::Error::Card(e) => GamesError::Card(Trouble::Card(e)),
        luneo_beam_games::Error::Damaged => GamesError::Damaged,
        luneo_beam_games::Error::TooLarge => GamesError::TooLarge,
    }
}
