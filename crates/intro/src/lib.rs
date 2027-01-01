//! What the receiver shows and plays while nobody sends: a small demo in the manner of the 8 and 16 bit computers, with
//! what is new in the middle. Plain computation, so that it runs on the PC too (examples/render.rs).
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod module;
mod scene;

use flyback_zip::inflate::{Inflate, Source};
pub use flyback_tune::{BARS, Bar, Spectrum};
pub use module::{Module, VOICES};
pub use scene::{Scene, Sound};

/// Every major version has a name, all of them from the Hitchhiker's Guide to the Galaxy.
const NAMES: [&str; 8] = ["Marvin", "Trillian", "Zaphod", "Ford", "Slartibartfast", "Deep Thought", "Agrajag", "Eddie"];

/// The name of this version.
pub fn release() -> &'static str {
    env!("CARGO_PKG_VERSION_MAJOR").parse().ok().and_then(|n: usize| NAMES.get(n)).copied().unwrap_or("Mostly Harmless")
}

/// Packed by build.rs.
static SONG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/song"));

const SONG_SIZE: usize = match usize::from_str_radix(env!("SONG_SIZE"), 10) {
    Ok(n) => n,
    Err(_) => panic!(),
};

/// What plays: "Digital Rendezvous" by Drozerix, or a song given at build time (build.rs).
pub struct Music(Module);

impl Music {
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self(Module::new())
    }

    /// From the beginning; silent if the song is of no use.
    pub fn restart(&mut self) {
        let mut packed = Source { data: SONG, at: 0, end: SONG.len() };
        if let Ok(song) = Inflate::raw().take(SONG_SIZE, &mut packed) {
            let _ = self.0.load(song);
        }
    }

    pub fn levels(&self) -> [u8; VOICES] {
        self.0.levels()
    }

    pub fn sample(&mut self) -> [i16; 2] {
        self.0.sample()
    }
}

/// `amplitude` * sine of `angle`/256 turns.
fn sine(angle: u32, amplitude: i32) -> i32 {
    flyback_tune::SINE[(angle & 255) as usize] as i32 * amplitude / 127
}
