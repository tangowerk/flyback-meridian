//! The emulators behind one interface: load a game, run it picture by picture, keep and take back its state. Plain
//! computation: no clock, no files, the same input always gives the same picture and sound, on the PC and on the Pi.
//!
//! ```
//! use luneo_beam_emu::{Emulator, Error, Input, Roms, System};
//!
//! let (name, data) = ("game.prg", [0x01, 0x08, 0x60]);
//! let mut roms = Roms::default();
//! roms.add("readme.txt", b"not a ROM"); // offer every file of the ROM directory, it takes what it knows
//! let system = System::of_file(name).unwrap();
//! for rom in system.missing(name, &roms) {
//!     println!("{} is missing: {}", rom.name, rom.files[0]);
//! }
//! assert!(matches!(Emulator::load(system, name, &data, &roms, 48_000, None), Err(Error::Roms(_))));
//! ```
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod c64;
mod disk;
mod input;
mod inside;
mod rom;

use alloc::{boxed::Box, string::String, vec::Vec};
use core::fmt;
use core::ops::{Deref, DerefMut};

pub use input::{Input, Keys, Pad};
pub use inside::Inside;
pub use rom::{Rom, Roms};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum System {
    C64,
}

impl System {
    pub const ALL: [System; 1] = [System::C64];

    pub fn name(self) -> &'static str {
        match self {
            System::C64 => "C64",
        }
    }

    /// Endings of the files it can load, in small letters.
    pub fn endings(self) -> &'static [&'static str] {
        match self {
            System::C64 => &["d64", "prg", "crt"],
        }
    }

    /// The system a file is for, by its ending.
    pub fn of_file(name: &str) -> Option<System> {
        System::ALL.into_iter().find(|s| s.endings().iter().any(|e| has_ending(name, e)))
    }

    pub fn roms(self) -> &'static [Rom] {
        match self {
            System::C64 => &c64::ROMS,
        }
    }

    /// What `game` still needs, for the menu to name.
    pub fn missing(self, game: &str, roms: &Roms) -> Vec<&'static Rom> {
        self.roms().iter().filter(|r| r.needed_by(game) && roms.get(r).is_none()).collect()
    }
}

/// Whether `name` ends in ".`ending`", in letters of any size.
fn has_ending(name: &str, ending: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| e.eq_ignore_ascii_case(ending))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Video {
    pub width: usize,
    pub height: usize,
    /// One picture lasts `ticks / clock` seconds, exactly.
    pub clock: u32,
    pub ticks: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    /// The system is starting or loading: it takes no input yet, and the caller may run it faster.
    Starting,
    Running,
    /// The game could not be started, in the words of the system; it runs on without it.
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A file that the system can't load, by its ending.
    Ending,
    Roms(Vec<&'static Rom>),
    /// The game is damaged or of a kind that isn't supported.
    Game(String),
    /// The changes on disk belong to another game or are damaged.
    Changes,
    /// The state belongs to another game or is damaged.
    State,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Ending => f.write_str("unknown kind of file"),
            Error::Roms(roms) => {
                f.write_str("missing:")?;
                roms.iter().enumerate().try_for_each(|(i, r)| write!(f, "{} {} ({})", if i > 0 { "," } else { "" }, r.name, r.files[0]))
            }
            Error::Game(why) => f.write_str(why),
            Error::Changes => f.write_str("the changes on disk don't fit the game"),
            Error::State => f.write_str("the state doesn't fit the game"),
        }
    }
}

impl core::error::Error for Error {}

/// What every system does.
pub trait Machine {
    fn video(&self) -> Video;

    /// Runs one picture with `input` held and appends its sound, left and right. A picture and its sound come together
    /// because sound left lying is made up for later, by every copy of the machine again.
    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>);

    /// Writes line `y` of the last picture as 0x00RRGGBB to the start of `out`.
    fn line(&self, y: usize, out: &mut [u32]);

    /// Samples per second; 0: none, which is faster. A change clicks.
    fn set_sound_rate(&mut self, rate: u32);

    fn progress(&self) -> &Progress;

    /// The whole machine with everything in it, also the system's ROMs: such files are not for others. Of a disk only what
    /// differs from its image.
    fn save_state(&mut self) -> Vec<u8>;

    /// Goes on from a state of the same game. After an error the machine is as before.
    fn load_state(&mut self, state: &[u8]) -> Result<(), Error>;

    /// All that differs on the game's disk from its image, for [`Emulator::load`] next time. `None` if nothing was
    /// written since the last call and no state was loaded; quick then.
    fn save_changes(&mut self) -> Option<Vec<u8>>;
}

/// A running game. A copy costs little (0.2 ms on the Pi): for read-ahead and rewind.
#[derive(Clone)]
pub enum Emulator {
    C64(Box<c64::C64>),
}

impl Emulator {
    /// Switches the system on with a game in it, which starts by itself ([`Machine::progress`]).
    /// `changes`: from [`Machine::save_changes`]; without them the disk is as in its image.
    pub fn load(system: System, name: &str, data: &[u8], roms: &Roms, sound_rate: u32, changes: Option<&[u8]>) -> Result<Emulator, Error> {
        if !system.endings().iter().any(|e| has_ending(name, e)) {
            return Err(Error::Ending);
        }
        let missing = system.missing(name, roms);
        if !missing.is_empty() {
            return Err(Error::Roms(missing));
        }
        let mut emulator = match system {
            System::C64 => Emulator::C64(Box::new(c64::C64::load(name, data, roms, changes)?)),
        };
        emulator.set_sound_rate(sound_rate);
        Ok(emulator)
    }

    pub fn system(&self) -> System {
        match self {
            Emulator::C64(_) => System::C64,
        }
    }

    /// The changes on disk in a state, for [`Emulator::load`]: they outlive a state that can't be loaded any more.
    pub fn changes_in(system: System, state: &[u8]) -> Option<&[u8]> {
        match system {
            System::C64 => c64::changes_in(state),
        }
    }

    /// A copy that is `frames` pictures ahead if `input` stays as it is, without sound. Its picture hides the time the game
    /// itself needs to react.
    pub fn ahead(&self, frames: u32, input: &Input) -> Emulator {
        let mut copy = self.clone();
        copy.set_sound_rate(0);
        for _ in 0..frames {
            copy.run_frame(input, &mut Vec::new());
        }
        copy
    }
}

impl Deref for Emulator {
    type Target = dyn Machine;

    fn deref(&self) -> &Self::Target {
        match self {
            Emulator::C64(m) => &**m,
        }
    }
}

impl DerefMut for Emulator {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Emulator::C64(m) => &mut **m,
        }
    }
}

/// A sum that tells contents apart and finds damage. Not against people who mean it.
pub fn sum(data: &[u8]) -> u64 {
    let step = |h: u64, v: u64| (h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    let (words, rest) = data.as_chunks::<8>();
    let h = words.iter().fold(data.len() as u64, |h, w| step(h, u64::from_le_bytes(*w)));
    rest.iter().fold(h, |h, b| step(h, *b as u64))
}
