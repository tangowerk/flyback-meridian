//! All guests behind one interface, the emulators and Flyback's own apps: load a game, run it picture by picture, keep and take back its state. Plain
//! computation: no clock, no files, the same input always gives the same picture and sound, on the PC and on the Pi.
//!
//! ```
//! use flyback_emu::{Emulator, Error, Input, Roms, System};
//!
//! let (name, data) = ("game.prg", [0x01, 0x08, 0x60]);
//! let mut roms = Roms::default();
//! roms.add("readme.txt", b"not a ROM"); // offer every file of the ROM directory, it takes what it knows
//! let system = System::of_file(name).unwrap();
//! for rom in roms.missing(system, name) {
//!     println!("{} is missing: {}", rom.name, rom.file());
//! }
//! assert!(matches!(Emulator::load(system, name, &data, &roms, 48_000, None), Err(Error::Roms(_))));
//! ```
//!
//! # How to add a system
//!
//! 1. An entry in the list of `crates/systems`: name, folder, endings, ROMs. From then on its games are listed, its folders are
//!    known and its missing ROMs are named, everywhere.
//! 2. A module here with a struct that is a [`Machine`]. For its folder it only says what it has (`Values` in inside.rs: memory,
//!    folders of values, files of a disk) and gives itself in [`Machine::inside`]. The frame of its states is in state.rs.
//! 3. Its `Core`, below, and a program with it: a file in `crates/apps/src/bin` and a line in `scripts/apps.sh`. The kernel itself has none.
//! 4. A game for it in `samples` of `crates/emu-check`, a free one. `cargo test -p flyback-emu-check --test every` then looks at
//!    all that is promised here, and says how long a picture takes.
//!
//! If it has disk drives, two things more, and they are heard: `DRIVE_SOUND` in the list of its options, and [`Machine::drives_did`], a line for each
//! drive with its motor and the place of its head. Whoever knows when the head moved says that, too; a system takes one of the recorded
//! kinds in `drives/kinds.rs`, and `drives/mod.rs` says how to add one. The rest is done here for all of them: sound, loudness, silence after a state was loaded.
//!
//! On the Pi a guest sees only its own memory, constants and what it is told: nothing here may have a `static` that changes.
//!
//! An app of Flyback's own is a system like the others, with `app` in its entry: it is stopped, kept, taken back and ended in the same way. What
//! an emulator doesn't need is at the end of [`Machine`]: files of its folder ([`Machine::wants`]), a mode of its
//! choice ([`Machine::screen`]) and options that are changed within ([`Machine::option`]). One that wants to call into the network is in
//! `System::may_call`.
//!
//! Then run it: `cargo test`, and a game on the card (`scripts/qemu-test.py systems` is the example). `probe.rs` is the smallest
//! system there is, a place to begin.
#![no_std]
// The probe does what no guest may: to test that it can't.
#![cfg_attr(not(feature = "probe"), forbid(unsafe_code))]
#![cfg_attr(feature = "probe", deny(unsafe_code))]

extern crate alloc;

mod a2600;
pub mod ahead;
mod amiga;
pub mod answer;
pub mod ask;
mod c64;
mod caller;
pub mod desk;
pub mod drives;
mod hard;
mod inside;
pub mod lace;
mod late;
mod mac;
mod megadrive;
mod meridian;
mod neogeo;
mod nes;
pub mod pace;
mod page;
mod pc;
mod phone;
mod player;
#[cfg(feature = "probe")]
mod probe;
mod radio;
pub mod rewind;
mod ringlet;
mod rom;
mod snes;
mod spectrum;
pub mod state;
mod vectrex;
mod viewer;
mod weather;

// What apps of others link as well: crates/flyback-app, which has a licence of its own.
mod crew {
    pub use flyback_app::{Alone, Chip, Crew, DRAWS, Draw, Job};
}
mod input {
    pub use flyback_app::{Input, Keys, Layout, Mouse, Pad, with_accent};
}
mod wish {
    pub use flyback_app::{Calling, DATA, JOURNAL, MOST, MOST_ENDINGS, MOST_FROM, MOST_WORDS, NOISE, PIECE, Told, Wish, are_words};
}

use alloc::{boxed::Box, string::String, vec::Vec};
use core::fmt;
use core::ops::{Deref, DerefMut};

pub use hard::journal::note as journal_note;
pub use flyback_systems::{has_ending, in_zip, is_zip};

pub use flyback_systems::{DRIVE_SOUND, DRIVE_SOUND_STANDARD, DRIVE_SOUNDS, DRIVES, Drives, FOR_ALL, INTERLACE, OPTIONS, RUN_AHEAD, WITHIN, app_of, drive_sound, modem_speed};

pub use input::{Input, Keys, Mouse, Pad};
pub use crew::{Alone, Chip, Crew, DRAWS, Draw, Job};
pub use inside::Inside;
pub use wish::{Calling, DATA, JOURNAL, MOST, MOST_ENDINGS, MOST_FROM, MOST_WORDS, NOISE, PIECE, Told, Wish, are_words};
pub use lace::Field;
pub use flyback_modem::{Book, Dialled, Modem, Target};
pub use flyback_pc486::Zone;
pub use flyback_systems::{Choice, Rom, System, buttons, others};
pub use phone::WRONG_NUMBER;
pub use rom::{Roms, Search};

/// What a picture is like: `Machine::video`.
pub use flyback_app::Video;

/// See [`Machine::memory`].
pub struct Memory<'a> {
    pub words: &'a mut [u16],
    /// For each page whether it was written since the one who looks set this to 0.
    pub touched: &'a mut [u8],
    /// Words in a page: a multiple of 64.
    pub page: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    /// The system is starting or loading: it takes no input yet, and the caller may run it faster.
    Starting,
    Running,
    /// The game could not be started, in the words of the system; it runs on without it.
    Failed(String),
    /// Somebody ended it from within: an app whose user has left. Its state is kept once more; whoever goes on from that isn't over.
    Over,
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
    /// The state is one of this game, but what is in it was arranged in another way then.
    OlderState,
    NewerState,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Ending => f.write_str("unknown kind of file"),
            Error::Roms(roms) => {
                f.write_str("missing:")?;
                roms.iter().enumerate().try_for_each(|(i, r)| write!(f, "{} {} ({})", if i > 0 { "," } else { "" }, r.name, r.file()))
            }
            Error::Game(why) => f.write_str(why),
            Error::Changes => f.write_str("the changes on disk don't fit the game"),
            Error::State => f.write_str("the state doesn't fit the game"),
            Error::OlderState => f.write_str("saved by an older version of Flyback"),
            Error::NewerState => f.write_str("saved by a newer version of Flyback"),
        }
    }
}

impl core::error::Error for Error {}

/// What every system does.
pub trait Machine: Send {
    /// Of the last picture, 768 x 576 at most. Rate and size may be others after any `run_frame`: whoever shows pictures asks
    /// after each one. The receiver keeps the display's mode as it was at the start, and stretches.
    fn video(&self) -> Video;

    /// Runs one picture with `input` held and appends its sound, left and right. A picture and its sound come together
    /// because sound left lying is made up for later, by every copy of the machine again.
    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>);

    /// The same with others that help. For machines that take longer than one processor has time; the result is the same.
    fn run_frame_with(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>, crew: &dyn Crew) {
        let _ = crew;
        self.run_frame(input, sound);
    }

    /// Writes line `y` of the last picture as 0x00RRGGBB to the start of `out`.
    fn line(&self, y: usize, out: &mut [u32]);

    /// The whole of it, line by line, `video`'s width times its height. For machines whose picture is work of its own: it is only done when somebody
    /// wants to see it, at its place at once, and others help.
    fn whole(&self, out: &mut [u32], crew: &dyn Crew) {
        let _ = crew;
        let width = self.video().width;
        out.chunks_exact_mut(width).enumerate().for_each(|(y, line)| self.line(y, line));
    }

    /// Samples per second; 0: none, which is faster. A change clicks.
    fn set_sound_rate(&mut self, rate: u32);

    fn progress(&self) -> &Progress;

    /// Ctrl+Alt+Del was pressed about a second ago, which this machine takes itself, and it didn't start again: whatever runs in it is hung, or
    /// doesn't want to hear of it. The kernel resets it then.
    fn is_stuck(&self) -> bool {
        false
    }

    /// Memory that code may run from, for a machine that makes some of its program: it is quicker then, and does the same.
    fn translate_into(&mut self, zone: Zone) {
        let _ = zone;
    }

    /// For the probe: damages what the kernel is answered.
    #[cfg(feature = "probe")]
    fn spoil(&mut self, answer: &mut Vec<u8>) {
        let _ = answer;
    }

    /// The whole machine with everything in it, also the system's ROMs: such files are not for others. Of a disk only what
    /// differs from its image.
    fn save_state(&mut self) -> Vec<u8>;

    /// The same behind what is in `out`, as quickly as possible: the game waits for it. The sum of the rest ([`state::finish`]) may be missing,
    /// whoever asks makes it later ([`state::Sealing`]). For machines with much memory.
    fn add_state(&mut self, out: &mut Vec<u8>) {
        out.extend(self.save_state());
    }

    /// Goes on from a state of the same game. After an error the machine is as before.
    fn load_state(&mut self, state: &[u8]) -> Result<(), Error>;

    /// The same for going back a few seconds in the running game: made many times a second beside its pictures, so it has to be quick, and never
    /// kept anywhere else. Written behind what is in `out`; what is the same as a moment ago should be at the same place, as only the
    /// difference is kept. What the next picture makes anew needn't be in it. False: this machine can't go back so.
    fn mark(&mut self, out: &mut Vec<u8>) -> bool {
        out.extend(self.save_state());
        true
    }

    /// Large memory that isn't in the marks, if the machine knows which parts of it were written: only those are looked at then.
    fn memory(&mut self) -> Option<Memory<'_>> {
        None
    }

    /// Goes back to a mark that this machine made; its `memory` is put back after that. Its picture is only right after the next `run_frame`.
    /// After an error it is no machine any more.
    fn back_to(&mut self, mark: &[u8]) -> Result<(), Error> {
        self.load_state(mark)
    }

    /// Whether there is something that the game writes and that stays when it is switched off, a disk or a battery's memory: then
    /// a reset can keep it or not.
    fn has_disk(&self) -> bool {
        false
    }

    /// How many drives there are to put the game's disks in. 0: the system has none, or this game no disk.
    fn drives(&self) -> usize {
        0
    }

    /// Which of the game's disks is in this drive, from 0. `None`: it is empty.
    fn disk(&self, drive: usize) -> Option<usize> {
        let _ = drive;
        None
    }

    /// Takes the disk out and puts this one in, or none, as a person would: the system may take a while to see it. What was written to the
    /// other one stays. A disk that is in another drive is taken out there. Between two pictures, and quick. False: there is no such disk or drive.
    fn insert(&mut self, drive: usize, disk: Option<usize>) -> bool {
        let _ = (drive, disk);
        false
    }

    /// All that differs on the game's disks from their images, for [`Emulator::load`] next time. `None` if nothing was
    /// written since the last call and no state was loaded; quick then.
    fn save_changes(&mut self) -> Option<Vec<u8>> {
        None
    }

    /// What its drives did in the last picture: their noise is made of it ([`drives`]). Only asked while somebody wants to hear it. Nothing in a
    /// machine without drives.
    fn drives_did(&mut self, doings: &mut drives::Doings) {
        let _ = doings;
    }

    /// The machine as a folder.
    fn inside(&mut self) -> &mut dyn Inside;

    /// The mode it wants on a CRT, by its name in the list of modes: people have set those to their TV set. It may be another one after any
    /// picture; then the TV set is black for a moment. `None`: the one made for its pictures.
    fn screen(&self) -> Option<&'static str> {
        None
    }

    /// Of a picture that is only every other line of a whole one, which two of them make in turn: the upper or the lower ones. Everything else about it
    /// is as with any other picture.
    fn field(&self) -> Option<Field> {
        None
    }

    /// For an app that goes from file to file: the name of the one it is at, in the folder of the first one.
    fn file(&self) -> Option<&str> {
        None
    }

    /// Which value of an option holds now, by their places in [`System::options`], if it can be set within: people do that in an app, and it is
    /// to be the same with the next file. Between two of its values the nearest one.
    fn option(&self, i: usize) -> Option<usize> {
        let _ = i;
        None
    }

    /// Sets one that [`Machine::option`] tells: after a state was loaded, which has its own.
    fn set_option(&mut self, i: usize, value: usize) {
        let _ = (i, value);
    }

    /// Something of the card it needs, asked for after every picture. One at a time: the next one only when it was told about this one. A
    /// state is made and loaded without it: whoever goes on from one asks again.
    fn wants(&mut self) -> Option<Wish> {
        None
    }

    /// What became of the wish, before some later picture.
    fn told(&mut self, answer: &Told) {
        let _ = answer;
    }

    /// Its modem, if there is one at its serial port, and the time by the clock that the modem goes by. What the network has to do with it, and that it
    /// is heard, is done outside for all machines ([`phone`]).
    fn with_modem(&mut self, f: &mut dyn FnMut(&mut Modem, u64)) {
        let _ = f;
    }

    /// Another one that is the same and goes its own way.
    fn copy(&self) -> Box<dyn Machine>;
}

/// What a game consists of.
#[derive(Clone, Copy, Debug)]
pub struct Game<'a> {
    /// Of the file it starts with. An emulator looks only at the ending. Empty: an app without a file.
    pub name: &'a str,
    /// Its disks in their order, or its only file.
    pub disks: &'a [&'a [u8]],
    /// The one it starts with, and whose sum its states go by.
    pub first: usize,
    /// Which value holds of each of [`System::options`]; what is missing is as usual.
    pub options: &'a [usize],
}

impl<'a> Game<'a> {
    /// The value of this option, by its place in the list.
    pub fn option(&self, system: System, i: usize) -> usize {
        let option = &system.options()[i];
        self.options.get(i).copied().filter(|v| *v < option.values.len()).unwrap_or(option.standard)
    }

    /// The file it starts with.
    pub fn data(&self) -> &'a [u8] {
        self.disks.get(self.first).copied().unwrap_or_default()
    }
}

type Load = fn(game: &Game, roms: &Roms, changes: Option<&[u8]>) -> Result<Box<dyn Machine>, Error>;

/// What this crate has to know of a system to begin with it.
#[derive(Clone, Copy)]
pub struct Core {
    load: Load,
    /// See [`Emulator::changes_in`].
    changes_in: fn(state: &[u8]) -> Option<&[u8]>,
}

impl Core {
    pub const C64: Core = Core { load: |game, roms, changes| Ok(Box::new(c64::C64::load(game, roms, changes)?)), changes_in: c64::changes_in };
    pub const AMIGA: Core = Core { load: |game, roms, changes| Ok(Box::new(amiga::Amiga::load(game, roms, changes)?)), changes_in: amiga::changes_in };
    pub const NES: Core = Core { load: |game, _, changes| Ok(Box::new(nes::Nes::load(game, changes)?)), changes_in: nes::changes_in };
    pub const RINGLET: Core = Core { load: |_, _, changes| Ok(Box::new(ringlet::Ringlet::load(changes)?)), changes_in: ringlet::changes_in };
    pub const PLAYER: Core = Core { load: |game, _, _| Ok(Box::new(player::Player::load(game)?)), changes_in: |_| None };
    pub const VIEWER: Core = Core { load: |game, _, _| Ok(Box::new(viewer::Viewer::load(game)?)), changes_in: |_| None };
    pub const NEOGEO: Core = Core { load: |game, _, changes| Ok(Box::new(neogeo::NeoGeo::load(game, changes)?)), changes_in: neogeo::changes_in };
    /// As an app from a file: with more memory, if there is a large room for it.
    pub const PC: Core = Core { load: |game, _, _| Ok(Box::new(pc::Pc::load(game, pc::MEMORY_OF_APP)?)), changes_in: |_| None };
    pub const PC_SMALL: Core = Core { load: |game, _, _| Ok(Box::new(pc::Pc::load(game, pc::MEMORY)?)), changes_in: |_| None };
    pub const MAC: Core = Core { load: |game, roms, _| Ok(Box::new(mac::Mac::load(game, roms)?)), changes_in: |_| None };
    pub const RADIO: Core = Core { load: |game, _, _| Ok(Box::new(radio::Radio::load(game)?)), changes_in: |_| None };
    pub const WEATHER: Core = Core { load: |_, _, _| Ok(Box::new(weather::Weather::load())), changes_in: |_| None };
    pub const MERIDIAN: Core = Core { load: |_, _, _| Ok(Box::new(meridian::Meridian::load())), changes_in: |_| None };
    pub const VECTREX: Core = Core { load: |game, roms, _| Ok(Box::new(vectrex::Vectrex::load(game, roms)?)), changes_in: |_| None };
    pub const SNES: Core = Core { load: |game, _, changes| Ok(Box::new(snes::Snes::load(game, changes)?)), changes_in: snes::changes_in };
    pub const A2600: Core = Core { load: |game, _, _| Ok(Box::new(a2600::A2600::load(game)?)), changes_in: |_| None };
    pub const MEGADRIVE: Core = Core { load: |game, _, changes| Ok(Box::new(megadrive::MegaDrive::load(game, changes)?)), changes_in: megadrive::changes_in };
    pub const SPECTRUM: Core = Core { load: |game, roms, _| Ok(Box::new(spectrum::Spectrum::load(game, roms)?)), changes_in: |_| None };
    #[cfg(feature = "probe")]
    pub const PROBE: Core = Core { load: |game, _, _| Ok(Box::new(probe::Probe::load(game)?)), changes_in: |_| None };
}

/// The systems that a guest knows. An app from a file only has its own, and the linker leaves the others out of it.
pub type Known = fn(System) -> Option<Core>;

/// What the kernel has in itself: nothing but the made-up system of its tests. All others are files, as `System::is_built_in` says, too.
pub fn built_in(system: System) -> Option<Core> {
    match system {
        #[cfg(feature = "probe")]
        System::Probe => Some(Core::PROBE),
        _ => None,
    }
}

/// All of them, for tests on the PC: as in a small room.
pub fn all(system: System) -> Option<Core> {
    match system {
        // They need more room, or the graphics chip.
        System::NeoGeo | System::Meridian | System::Mac => None,
        System::C64 => Some(Core::C64),
        System::Amiga => Some(Core::AMIGA),
        System::Nes => Some(Core::NES),
        System::Pc => Some(Core::PC_SMALL),
        System::Ringlet => Some(Core::RINGLET),
        System::Player => Some(Core::PLAYER),
        System::Viewer => Some(Core::VIEWER),
        System::Radio => Some(Core::RADIO),
        System::Weather => Some(Core::WEATHER),
        System::Vectrex => Some(Core::VECTREX),
        System::Snes => Some(Core::SNES),
        System::A2600 => Some(Core::A2600),
        System::Spectrum => Some(Core::SPECTRUM),
        System::MegaDrive => Some(Core::MEGADRIVE),
        system => built_in(system),
    }
}

/// The image of an empty disk for this system, a file with the first ending that is a disk: formatted, with this name (what the system doesn't
/// know in it is left out), or unformatted. `None`: there are none. The kernel makes them itself, also of systems whose program is a file.
pub fn blank_disk(system: System, name: Option<&str>) -> Option<Vec<u8>> {
    match system {
        System::C64 => c64::blank_disk(name),
        System::Amiga => Some(amiga::blank::blank_disk(name)),
        _ => None,
    }
}

/// A running game. A copy costs little (0.2 ms on the Pi): for read-ahead and rewind.
pub struct Emulator {
    system: System,
    machine: Box<dyn Machine>,
    /// Samples per second.
    rate: u32,
    /// Of its drives. Outside of the machine, so that nothing in it depends on whether it is heard.
    noise: drives::Mixer,
    /// What its modem says goes this way, also outside.
    phone: phone::Phone,
}

impl rewind::Marked for Emulator {
    fn mark(&mut self, out: &mut Vec<u8>) -> bool {
        self.machine.mark(out)
    }

    fn back_to(&mut self, mark: &[u8]) -> Result<(), Error> {
        self.machine.back_to(mark)
    }

    fn memory(&mut self) -> Option<Memory<'_>> {
        self.machine.memory()
    }
}

impl Clone for Emulator {
    fn clone(&self) -> Self {
        Self { system: self.system, machine: self.machine.copy(), rate: self.rate, noise: self.noise.clone(), phone: self.phone.clone() }
    }
}

impl Emulator {
    /// Switches the system on with a game in it, which starts by itself ([`Machine::progress`]).
    /// `changes`: from [`Machine::save_changes`]; without them the disk is as in its image.
    pub fn load(system: System, name: &str, data: &[u8], roms: &Roms, sound_rate: u32, changes: Option<&[u8]>) -> Result<Emulator, Error> {
        Self::load_game(system, &Game { name, disks: &[data], first: 0, options: &[] }, roms, sound_rate, changes)
    }

    /// The same for a game with several disks.
    pub fn load_game(system: System, game: &Game, roms: &Roms, sound_rate: u32, changes: Option<&[u8]>) -> Result<Emulator, Error> {
        Self::load_known(all, system, game, roms, sound_rate, changes)
    }

    /// The same if it is one of these systems.
    pub fn load_known(known: Known, system: System, game: &Game, roms: &Roms, sound_rate: u32, changes: Option<&[u8]>) -> Result<Emulator, Error> {
        let core = known(system).ok_or(Error::Ending)?;
        let name = game.name;
        if !(system.can_load(name) || name.is_empty() && system.about().alone) {
            return Err(Error::Ending);
        }
        let missing = roms.missing(system, name);
        if !missing.is_empty() {
            return Err(Error::Roms(missing));
        }
        let mut emulator = Emulator { system, machine: (core.load)(game, roms, changes)?, rate: 0, noise: drives::Mixer::default(), phone: phone::Phone::default() };
        emulator.set_drive_sound(system.drive_sound().map_or(0, |i| drive_sound(game.option(system, i), DRIVE_SOUND_STANDARD)));
        emulator.set_sound_rate(sound_rate);
        Ok(emulator)
    }

    pub fn system(&self) -> System {
        self.system
    }

    /// How loud the drives are, one of [`flyback_systems::DRIVE_SOUNDS`]. At once.
    pub fn set_drive_sound(&mut self, value: usize) {
        self.noise.set_level(value);
    }

    // The machine's own, and the noise of its drives with it.

    /// See [`Machine::run_frame`].
    pub fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        self.run_frame_with(input, sound, &Alone);
    }

    /// See [`Machine::run_frame_with`].
    pub fn run_frame_with(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>, crew: &dyn Crew) {
        let before = sound.len();
        self.machine.run_frame_with(input, sound, crew);
        self.noise.add(&mut *self.machine, &mut sound[before..]);
        let mut sounding = None;
        self.machine.with_modem(&mut |modem, now| sounding = modem.sounding(now));
        self.phone.turn();
        self.phone.add(sounding, self.rate, &mut sound[before..]);
    }

    /// See [`Machine::wants`]; and what its modem wants.
    pub fn wants(&mut self) -> Option<Wish> {
        if let Some(wish) = self.machine.wants() {
            return Some(wish);
        }
        let mut wish = None;
        self.machine.with_modem(&mut |modem, _| wish = self.phone.wants(modem));
        wish
    }

    /// See [`Machine::told`].
    pub fn told(&mut self, told: &Told) {
        if self.phone.waits() {
            self.machine.with_modem(&mut |modem, now| self.phone.told(told, modem, now));
        } else {
            self.machine.told(told);
        }
    }

    /// A picture of what will be if nothing changes, only to be looked at: nobody hears it, nor its drives. Whoever wants one goes back to a mark of just
    /// before when it is drawn, and all is as if it had never been.
    pub fn run_ahead(&mut self, input: &Input, crew: &dyn Crew) {
        self.machine.set_sound_rate(0);
        self.machine.run_frame_with(input, &mut Vec::new(), crew);
    }

    /// It is somewhere else than its drives were heard.
    pub fn went_back(&mut self) {
        self.noise.forget();
        self.hang_up();
    }

    /// What it waits for is only news of its modem: they can come in any picture.
    pub fn is_on_the_phone(&self) -> bool {
        self.phone.waits()
    }

    /// Whoever was on the line isn't any more.
    fn hang_up(&mut self) {
        self.phone.forget();
        self.machine.with_modem(&mut |modem, now| modem.forget_call(now));
    }

    /// See [`Machine::set_sound_rate`].
    pub fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
        self.machine.set_sound_rate(rate);
        self.noise.set_rate(rate);
    }

    /// See [`Machine::load_state`].
    pub fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        self.machine.load_state(state)?;
        self.noise.forget();
        self.hang_up();
        Ok(())
    }

    /// The changes on disk in a state, for [`Emulator::load`]: they outlive a state that can't be loaded any more.
    pub fn changes_in(system: System, state: &[u8]) -> Option<&[u8]> {
        Self::changes_known(all, system, state)
    }

    /// The same if it is one of these systems.
    pub fn changes_known(known: Known, system: System, state: &[u8]) -> Option<&[u8]> {
        (known(system)?.changes_in)(state)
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
        &*self.machine
    }
}

impl DerefMut for Emulator {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut *self.machine
    }
}

/// Place of the value that is nearest to this one.
fn nearest(values: &[u16], to: u16) -> usize {
    (0..values.len()).min_by_key(|i| values[*i].abs_diff(to)).unwrap_or(0)
}

/// A sum that tells contents apart and finds damage. Not against people who mean it.
pub fn sum(data: &[u8]) -> u64 {
    sum_on(data.len() as u64, data)
}

/// The sum of more, which begins with the length of all. Every piece but the last one is a multiple of 8 long.
fn sum_on(before: u64, data: &[u8]) -> u64 {
    let step = |h: u64, v: u64| (h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    let (words, rest) = data.as_chunks::<8>();
    let h = words.iter().fold(before, |h, w| step(h, u64::from_le_bytes(*w)));
    rest.iter().fold(h, |h, b| step(h, *b as u64))
}
