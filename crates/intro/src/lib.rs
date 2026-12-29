//! What the receiver shows and plays while nobody sends: a small demo in the manner of the 8 and 16 bit computers, with
//! what is new in the middle. Plain computation, so that it runs on the PC too (examples/render.rs).
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod module;
mod scene;
mod tune;

pub use luneo_beam_tune::{BARS, Bar, Spectrum};
pub use module::Module;
pub use scene::{Scene, Sound};
pub use tune::{Tune, VOICES};

/// Every major version has a name, all of them from the Hitchhiker's Guide to the Galaxy.
const NAMES: [&str; 8] = ["Marvin", "Trillian", "Zaphod", "Ford", "Slartibartfast", "Deep Thought", "Agrajag", "Eddie"];

/// The name of this version.
pub fn release() -> &'static str {
    env!("CARGO_PKG_VERSION_MAJOR").parse().ok().and_then(|n: usize| NAMES.get(n)).copied().unwrap_or("Mostly Harmless")
}

/// What plays: a song given at build time (build.rs), otherwise the own tune.
#[cfg(not(song))]
pub type Music = Tune;

#[cfg(song)]
pub use song::Music;

#[cfg(song)]
mod song {
    use crate::{Module, VOICES};

    static SONG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/song.xm"));

    pub struct Music(Module);

    impl Music {
        #[allow(clippy::new_without_default)]
        pub const fn new() -> Self {
            Self(Module::new())
        }

        /// From the beginning; silent if the song is of no use.
        pub fn restart(&mut self) {
            let _ = self.0.load(SONG);
        }

        pub fn levels(&self) -> [u8; VOICES] {
            self.0.levels()
        }

        pub fn sample(&mut self) -> [i16; 2] {
            self.0.sample()
        }
    }
}

/// `amplitude` * sine of `angle`/256 turns.
fn sine(angle: u32, amplitude: i32) -> i32 {
    luneo_beam_tune::SINE[(angle & 255) as usize] as i32 * amplitude / 127
}
