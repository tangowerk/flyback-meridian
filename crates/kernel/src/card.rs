//! Kernels on the SD card. An update goes next to the running kernel and is started once, by way of tryboot.txt, which
//! the firmware reads instead of config.txt after a restart with a flag. Only a kernel that works then puts itself
//! into config.txt, in one write of a single sector. Until then every other start brings the old one back.

use crate::{global::Global, println, sd::{self, Card}, time};
use core::cell::Cell;
#[cfg(feature = "test-keys")]
use luneo_beam_games::{GameId, Stored};
use luneo_beam_games::{Files, Library, Load, State};
use luneo_beam_menu::{FILE_LEN, Settings};
use luneo_beam_proto as proto;
use embedded_sdmmc::{Mode, TimeSource, Timestamp, VolumeIdx, VolumeManager};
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
}

impl From<embedded_sdmmc::Error<sd::Error>> for Error {
    fn from(e: embedded_sdmmc::Error<sd::Error>) -> Self {
        Self::Files(e)
    }
}

/// There is no clock.
struct NoTime;
impl TimeSource for NoTime {
    fn get_timestamp(&self) -> Timestamp {
        Timestamp { year_since_1970: 56, zero_indexed_month: 0, zero_indexed_day: 0, hours: 0, minutes: 0, seconds: 0 }
    }
}

type Directory<'a> = embedded_sdmmc::Directory<'a, Card, NoTime, 4, 4, 1>;

fn with_card<T>(f: impl FnOnce(&Directory) -> Result<T, Error>) -> Result<T, Error> {
    let manager = VolumeManager::new(Card::new().map_err(Error::Card)?, NoTime);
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
    file.write(data)?;
    file.close()?;
    verify(root, name, data)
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
    let read = |name| {
        let file = root.open_file_in_dir(name, Mode::ReadOnly).ok()?;
        let mut data = [0; FILE_LEN];
        (file.read(&mut data).ok()? == FILE_LEN).then(|| Settings::read(&data))?
    };
    match SETTINGS.map(read) {
        [Some(a), Some(b)] => Some(if a.number.wrapping_sub(b.number) as i32 > 0 { a } else { b }),
        [a, b] => a.or(b),
    }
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

/// The build that always starts.
pub fn build() -> Result<u64, Error> {
    with_card(|root| Ok(config::build(Config::read(root, CONFIG)?.text())))
}

/// Reading for games goes on for this long in a turn of the main loop, and then for the block that has begun (0.3 ms): the
/// sound has 4 ms.
const PIECE_US: u64 = 1000;

static LIBRARY: Global<Library> = Global::new(Library::new());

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
    #[cfg(feature = "test-keys")]
    trial: Trial,
}

impl Shelf {
    /// # Safety
    /// Once.
    pub unsafe fn new() -> Self {
        Self {
            // SAFETY: the caller calls once.
            library: unsafe { LIBRARY.get() },
            files: None, wanted: Cell::new(false), began: 0, longest: 0,
            #[cfg(feature = "test-keys")]
            trial: Trial { game: Cell::new(None), load: None, began: 0, turns: 0 },
        }
    }

    pub fn library(&self) -> &Library {
        self.library
    }

    /// Reads the list from the card, from the next turn on.
    pub fn read(&self) {
        self.wanted.set(true);
    }

    /// Call in every turn of the main loop.
    pub fn poll(&mut self) {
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
        #[cfg(feature = "test-keys")]
        self.poll_trial();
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
    #[cfg_attr(not(feature = "test-keys"), expect(dead_code, reason = "the emulator comes later"))]
    pub fn load(&mut self, load: &mut Load, buffer: &mut [u8]) -> Result<bool, GamesError> {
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

/// Loads the files of a game that is played, to see that they arrive.
#[cfg(feature = "test-keys")]
struct Trial {
    game: Cell<Option<GameId>>,
    load: Option<(GameId, usize, Load)>,
    began: u64,
    turns: u32,
}

#[cfg(feature = "test-keys")]
static BUFFER: Global<[u8; 2 << 20]> = Global::new([0; 2 << 20]);

#[cfg(feature = "test-keys")]
impl Shelf {
    pub fn try_loading(&self, game: GameId) {
        self.trial.game.set(Some(game));
    }

    fn poll_trial(&mut self) {
        let file = |library: &Library, id, i| library.disks(id).nth(i).map(|d| d.stored).map(|s: Stored| (id, i, Load::new(s)));
        if let Some(id) = self.trial.game.take() {
            self.trial.load = file(self.library, id, 0);
            (self.trial.began, self.trial.turns) = (time::micros(), 0);
        }
        let Some((id, i, mut load)) = self.trial.load.take() else { return };
        // SAFETY: the only place that uses it, and never twice at the same time.
        let buffer = unsafe { BUFFER.get() };
        self.trial.turns += 1;
        match self.load(&mut load, buffer) {
            Ok(false) => self.trial.load = Some((id, i, load)),
            Ok(true) => {
                let (a, b) = buffer[..load.len()].iter().fold((1u32, 0u32), |(a, b), &x| ((a + x as u32) % 65521, (b + a + x as u32) % 65521));
                println!("loaded {} bytes in {} us, {} turns, sum {:08x}", load.len(), time::micros() - self.trial.began, self.trial.turns, b << 16 | a);
                self.trial.load = file(self.library, id, i + 1);
                (self.trial.began, self.trial.turns) = (time::micros(), 0);
            }
            Err(e) => println!("not loaded: {e:?}"),
        }
    }
}
