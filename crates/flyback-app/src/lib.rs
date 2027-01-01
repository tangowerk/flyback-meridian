//! Apps for Flyback. One is a value with a few functions, called for every picture:
//!
//! ```
//! use flyback_app::{App, Flyback, Crew, Input, Pad, Size, Start};
//!
//! struct Square { x: usize }
//!
//! impl App for Square {
//!     fn start(_: &Start, _: &mut Flyback) -> Result<Self, String> {
//!         Ok(Square { x: 0 })
//!     }
//!     fn size(&self) -> Size {
//!         Size::PAL
//!     }
//!     fn run(&mut self, input: &Input, flyback: &mut Flyback) {
//!         if input.pads[0].has(Pad::RIGHT) {
//!             self.x = (self.x + 1) % 300;
//!         }
//!         if input.keys.has(0x29) {
//!             flyback.leave(); // Escape
//!         }
//!     }
//!     fn draw(&mut self, picture: &mut [u32], _: &dyn Crew) {
//!         picture.fill(0x20_2040);
//!         for line in picture.chunks_exact_mut(320).skip(100).take(20) {
//!             line[self.x..self.x + 20].fill(0xFF_C040);
//!         }
//!     }
//! }
//! ```
//!
//! `app!(Square);` makes a program of it: for Flyback, or for a PC, where it opens a window. `docs/apps.md` in Flyback's repository begins at the
//! beginning, with a folder to copy and the tool `flyback app`, which builds and packs.
//!
//! An app has no operating system below it: no threads, no files, no sockets. It never waits. Whatever it wants of Flyback it asks for with
//! [`Flyback::ask`], and hears of it in [`App::told`] some pictures later.
//!
//! `ask` and `answer` are what goes back and forth as bytes, for Flyback itself.
#![no_std]
#![deny(unsafe_code)]

extern crate alloc;
#[cfg(not(target_os = "none"))]
extern crate std;

pub mod answer;
pub mod ask;
#[allow(unsafe_code)]
mod calls;
mod canvas;
mod crew;
mod desk;
mod field;
mod folder;
#[cfg(all(target_os = "none", feature = "program"))]
#[allow(unsafe_code)]
pub mod guest;
#[cfg(any(all(target_os = "none", feature = "program"), test))]
#[allow(unsafe_code)]
mod heap;
mod input;
#[cfg(not(target_os = "none"))]
// Without a window nobody goes back to a state.
#[cfg_attr(not(feature = "window"), allow(dead_code))]
pub mod pc;
pub mod reach;
pub mod state;
pub mod typing;
mod wish;

use alloc::{collections::VecDeque, string::String, vec::Vec};

pub use answer::{DRIVES, OPTIONS};
pub use calls::Calls;
pub use canvas::Canvas;
pub use crew::{Alone, Chip, Crew, DRAWS, Draw, Job};
pub use desk::{Desk, Host};
pub use field::Field;
pub use folder::{Entry, Fault, Kind};
pub use input::{Input, Keys, Mouse, Pad};
pub use typing::{Key, Layout, Typing, with_accent};
pub use wish::{Calling, DATA, JOURNAL, MOST, MOST_ENDINGS, MOST_FROM, MOST_WORDS, NOISE, PIECE, Told, Wish, are_words};

/// Left and right.
pub type Sample = [i16; 2];

/// Why there is no app, as Flyback understands it. One of an app's own only ever is `Game` or `State`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A file that it can't load, by its ending.
    Ending,
    /// By their places in Flyback's own list.
    Roms(Vec<usize>),
    /// Why it can't begin, in words for a person.
    Game(String),
    Changes,
    /// The state belongs to another file or is damaged.
    State,
    OlderState,
    NewerState,
}

/// What a picture is like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Video {
    pub width: usize,
    pub height: usize,
    /// One picture lasts `ticks / clock` seconds, exactly.
    pub clock: u32,
    pub ticks: u32,
}

/// The same under the name that an app has for it.
pub type Size = Video;

impl Video {
    /// Pictures that a TV set shows as they are, 50 and 60 a second: one line of these is one of its lines.
    pub const PAL: Size = Video { width: 320, height: 256, clock: 50, ticks: 1 };
    pub const NTSC: Size = Video { width: 320, height: 240, clock: 60, ticks: 1 };
    /// The largest there is, as interlaced lines on a TV set: whatever is only one line high flickers there.
    pub const LARGE: Size = Video { width: 720, height: 576, clock: 50, ticks: 1 };
}

/// What an app begins with.
#[derive(Clone, Copy, Debug)]
pub struct Start<'a> {
    /// Name of the file it was started with, without its folder. Empty: without one.
    pub name: &'a str,
    /// All that is in it.
    pub data: &'a [u8],
    /// Which value holds of each option in its description, from 0.
    pub options: &'a [usize],
    /// What somebody has typed behind its name (`hello you there`), or the link that they have opened: at most [`MOST_WORDS`] bytes without control characters.
    /// Flyback knows nothing of them, so the app looks whether they are of any use. Empty: there are none. Only for an app whose app.txt says `words: yes` or `opens: http`.
    ///
    /// With them it may also go on from a state (`restore` comes after `start`): the words count then, they are newer.
    pub words: &'a str,
}

impl Start<'_> {
    /// Of this option, by its place in the description.
    pub fn option(&self, i: usize) -> usize {
        self.options.get(i).copied().unwrap_or(0)
    }
}

/// An app. Every function returns soon: it has a 50th of a second for a picture, and after five seconds Flyback ends it.
pub trait App: Sized + 'static {
    /// `Err`: why it can't, in words for a person.
    fn start(start: &Start, flyback: &mut Flyback) -> Result<Self, String>;

    /// Of its next picture: at most 768 x 576. A TV set's picture is 4:3, whatever this is. It may change, but the display keeps the lines
    /// that it had at the start, and stretches.
    fn size(&self) -> Size;

    /// One picture further, with what is held in the meantime. Its sound goes to [`Flyback::sound`].
    fn run(&mut self, input: &Input, flyback: &mut Flyback);

    /// The picture as it is now, line by line, 0x00RRGGBB: `size`'s width times its height. What was there before is not the last one. Now and then
    /// it is asked for twice, or not at all.
    fn draw(&mut self, picture: &mut [u32], crew: &dyn Crew);

    /// What became of something that it asked for. Only [`Told::Words`] comes by itself.
    fn told(&mut self, wish: Wish, told: Told, flyback: &mut Flyback) {
        let _ = (wish, told, flyback);
    }

    /// Everything that it needs to go on from here later: Flyback keeps that when somebody else needs its memory, and when a person wants it to.
    /// Nothing, as long as an app doesn't say more: then it begins anew.
    fn keep(&mut self) -> Vec<u8> {
        Vec::new()
    }

    /// Goes on from what `keep` has written, perhaps in an older version of this app, after a `start`. `Err`: it can't, and nothing has changed.
    #[allow(clippy::result_unit_err)]
    fn restore(&mut self, kept: &[u8], flyback: &mut Flyback) -> Result<(), ()> {
        let (_, _) = (kept, flyback);
        Ok(())
    }

    /// The name of the mode it is made for, one of Flyback's list: `576i50`, `288p50`. `None`: the one that suits its size.
    fn mode(&self) -> Option<&str> {
        None
    }

    /// The file it is at, if it goes from one to the next in the folder of the first one.
    fn file(&self) -> Option<&str> {
        None
    }

    /// The value of an option that can also be set within: Flyback keeps it for the next time. `None`: this one can't.
    fn option(&self, i: usize) -> Option<usize> {
        let _ = i;
        None
    }

    fn set_option(&mut self, i: usize, value: usize) {
        let _ = (i, value);
    }

    /// Something that can be read in the shell while it runs, `cat /NAME/score`: names of small letters and what is behind them. Good for looking
    /// into an app on a real Pi, too.
    fn values(&mut self) -> Vec<(&'static str, String)> {
        Vec::new()
    }

    /// Somebody writes to one of them. False: it can't be changed, or not to this.
    fn set_value(&mut self, name: &str, text: &str) -> bool {
        let (_, _) = (name, text);
        false
    }
}

/// What an app has of the world while it is at work.
pub struct Flyback<'a> {
    sound: &'a mut Vec<Sample>,
    rate: u32,
    wishes: &'a mut VecDeque<Wish>,
    left: &'a mut bool,
    failed: &'a mut Option<String>,
    host: &'a dyn Host,
}

impl Flyback<'_> {
    /// Samples per second, usually 48000. 0: nobody listens.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Left and right, behind what is there. As much as one picture lasts, or it is heard: [`Flyback::samples`] says how many those are.
    pub fn sound(&mut self) -> &mut Vec<Sample> {
        self.sound
    }

    /// How many samples belong to picture number `n` of such a `size`, counted from 0: not always the same, but right in the long run.
    pub fn samples(&self, size: Size, n: u64) -> usize {
        let until = |n: u64| n as u128 * size.ticks as u128 * self.rate as u128 / size.clock.max(1) as u128;
        (until(n + 1) - until(n)) as usize
    }

    /// Flyback does one after the other, in this order, and says what became of each in [`App::told`].
    pub fn ask(&mut self, wish: Wish) {
        self.wishes.push_back(wish);
    }

    /// How many of them are still to be answered.
    pub fn asked(&self) -> usize {
        self.wishes.len()
    }

    /// The user has left: this is its last picture.
    pub fn leave(&mut self) {
        *self.left = true;
    }

    /// It can't go on, and says why in words for a person.
    pub fn fail(&mut self, why: &str) {
        *self.failed = Some(why.into());
    }

    /// Processors that help.
    pub fn crew(&self) -> &dyn Crew {
        self.host.crew()
    }

    /// A clock that only goes on, to measure how long something takes. For the time of the day there is [`Wish::Time`].
    pub fn micros(&self) -> u64 {
        self.host.micros()
    }

    /// Bytes of memory that are in use, and how many there are for the app in all. What is left may be in pieces: something large needs more than its size.
    /// Asking for more than there is ends the app.
    pub fn memory(&self) -> (usize, usize) {
        (self.host.used(), self.host.all())
    }
}

/// [`Flyback::micros`], for whoever has no `Flyback` at hand: deep in a library, or while it draws. Only a program has it, not Flyback itself.
#[cfg(any(feature = "program", not(target_os = "none")))]
pub fn micros() -> u64 {
    #[cfg(target_os = "none")]
    return guest::micros();
    #[cfg(not(target_os = "none"))]
    pc::micros()
}

/// [`Flyback::memory`], the same way.
#[cfg(any(feature = "program", not(target_os = "none")))]
pub fn memory() -> (usize, usize) {
    #[cfg(target_os = "none")]
    return guest::memory();
    #[cfg(not(target_os = "none"))]
    pc::memory()
}

/// Makes the program: `app!(Hello);`. `app!(Hello, stack = 16);` gives it a stack of 16 MB instead of 2, out of its memory.
#[macro_export]
macro_rules! app {
    ($app:ty) => {
        $crate::app!($app, stack = 0);
    };
    ($app:ty, stack = $megabytes:expr) => {
        #[cfg(target_os = "none")]
        #[unsafe(no_mangle)]
        extern "C" fn flyback_app_answer(told: *const u8, len: usize, hands: usize, end: usize) -> $crate::guest::Answer {
            static MINE: $crate::guest::Mine<$app> = $crate::guest::Mine::new();
            // SAFETY: only `_start` calls this, with what the kernel says.
            unsafe { $crate::guest::answer([told as usize, len, hands, end], &MINE, $megabytes << 20) }
        }
        #[cfg(not(target_os = "none"))]
        fn main() {
            $crate::pc::main::<$app>(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/app.txt")), env!("CARGO_MANIFEST_DIR"));
        }
    };
}
