//! The play as an app for Flyback. Space pauses, left and right go from scene to scene, Escape ends it; at its end it begins again.
#![cfg_attr(target_os = "none", no_std, no_main)]

extern crate alloc;

use alloc::{format, string::String, vec::Vec};

use badapple::play::{LENGTH, Play, scenes};
use badapple::score::Band;
use flyback_app::{App, Flyback, Crew, Input, Job, Pad, Size, Start};
use flyback_shadow::Hands;

const SIZES: [Size; 2] = [Size::LARGE, Size { width: 720, height: 480, clock: 60, ticks: 1 }];
/// Places on a USB keyboard.
const ESCAPE: u8 = 0x29;
const SPACE: u8 = 0x2C;
const ENTER: u8 = 0x28;
const RIGHT: u8 = 0x4F;
const LEFT: u8 = 0x50;

struct Helpers<'a>(&'a dyn Crew);

impl Hands for Helpers<'_> {
    fn work(&self, jobs: &mut [&mut (dyn FnMut() + Send)]) {
        let mut jobs: Vec<Job> = jobs.iter_mut().map(|j| &mut **j as Job).collect();
        self.0.work(&mut jobs);
    }
}

/// How long something took: the longest, and all together, in microseconds.
#[derive(Clone, Copy, Default)]
struct Took {
    most: u64,
    sum: u64,
    count: u64,
}

impl Took {
    fn add(&mut self, micros: u64) {
        (self.most, self.sum, self.count) = (self.most.max(micros), self.sum + micros, self.count + 1);
    }
}

/// So many pictures after its start it doesn't listen to keys.
const DEAF: u64 = 25;
/// Whoever comes back later than this, in microseconds, sees the play from its beginning.
const LATER: u64 = 600_000_000;

struct Shadows {
    size: Size,
    play: Play,
    band: Band,
    /// Pictures of the play so far, and pictures at all, also those of a pause.
    pictures: u64,
    all: u64,
    is_paused: bool,
    held: [bool; 3],
    /// For each scene: figures and cloth, sound, drawing.
    took: Vec<[Took; 3]>,
}

impl Shadows {
    fn seconds(&self) -> f32 {
        (self.pictures as f64 * self.size.ticks as f64 / self.size.clock as f64) as f32
    }

    fn go_to(&mut self, seconds: f32) {
        // A picture later, or it would be the end of the scene before.
        self.pictures = (seconds as f64 * self.size.clock as f64 / self.size.ticks as f64) as u64 + (seconds > 0.0) as u64;
        self.band.seek(self.seconds());
    }
}

impl App for Shadows {
    fn start(start: &Start, flyback: &mut Flyback) -> Result<Self, String> {
        let size = SIZES[start.option(0).min(1)];
        // Nobody listens: it still needs a rate to count with.
        let band = Band::new(if flyback.rate() == 0 { 48_000 } else { flyback.rate() });
        Ok(Self {
            size, play: Play::new(size.width, size.height), band, pictures: 0, all: 0, is_paused: false, held: [false; 3], took: scenes().iter().map(|_| Default::default()).collect(),
        })
    }

    fn size(&self) -> Size {
        self.size
    }

    fn mode(&self) -> Option<&str> {
        Some(if self.size.clock == 60 { "480i60" } else { "576i50" })
    }

    fn run(&mut self, input: &Input, flyback: &mut Flyback) {
        if input.keys.has(ESCAPE) {
            // A game goes on where it was, the next time. A play begins.
            self.go_to(0.0);
            return flyback.leave();
        }
        let pad = |button| input.pads.iter().any(|p| p.has(button));
        let held = [input.keys.has(SPACE) || input.keys.has(ENTER) || pad(Pad::FIRE) || pad(Pad::START), input.keys.has(LEFT) || pad(Pad::LEFT), input.keys.has(RIGHT) || pad(Pad::RIGHT)];
        // The key that has started it, or said yes to a reset, is often still down: it means nothing here.
        let is_new = self.all < DEAF;
        let [pause, back, on]: [bool; 3] = core::array::from_fn(|i| held[i] && !self.held[i] && !is_new);
        self.held = held;
        self.is_paused ^= pause;
        let (now, all) = (self.seconds(), scenes());
        if back {
            // To the beginning of this one, and from there to the one before.
            self.go_to(all.iter().rev().find(|s| s.0 < now - 1.0).map_or(0.0, |s| s.0));
        }
        if on {
            self.go_to(all.iter().find(|s| s.0 > now).map_or(0.0, |s| s.0));
        }
        let samples = flyback.samples(self.size, self.all);
        self.all += 1;
        if self.is_paused && !back && !on {
            let sound = flyback.sound();
            sound.resize(sound.len() + samples, [0; 2]);
            return;
        }
        if self.seconds() >= LENGTH {
            self.go_to(0.0);
        }
        let begun = flyback.micros();
        self.play.go(self.seconds());
        let moved = flyback.micros();
        flyback.sound().extend((0..samples).map(|_| self.band.sample()));
        self.pictures += 1;
        let took = &mut self.took[self.play.number_of_scene()];
        took[0].add(moved - begun);
        took[1].add(flyback.micros() - moved);
    }

    fn draw(&mut self, picture: &mut [u32], crew: &dyn Crew) {
        let begun = flyback_app::micros();
        self.play.draw(picture, &Helpers(crew));
        self.took[self.play.number_of_scene()][2].add(flyback_app::micros() - begun);
    }

    fn keep(&mut self) -> Vec<u8> {
        [&self.seconds().to_le_bytes()[..], &flyback_app::micros().to_le_bytes(), env!("CARGO_PKG_VERSION").as_bytes()].concat()
    }

    fn restore(&mut self, kept: &[u8], flyback: &mut Flyback) -> Result<(), ()> {
        // It goes on for whoever looked at something else in between. After a restart, or in another version, a play begins.
        if let Some((seconds, rest)) = kept.split_first_chunk() && let Some((when, version)) = rest.split_first_chunk() {
            let (seconds, away) = (f32::from_le_bytes(*seconds), flyback.micros().checked_sub(u64::from_le_bytes(*when)));
            if version == env!("CARGO_PKG_VERSION").as_bytes() && away.is_some_and(|a| a < LATER) && (0.0..LENGTH).contains(&seconds) {
                self.go_to(seconds);
            }
        }
        Ok(())
    }

    fn values(&mut self) -> Vec<(&'static str, String)> {
        // Microseconds of each scene: in the middle and at most, for figures, sound and drawing.
        let one = |t: &Took| format!("{}/{}", t.sum / t.count.max(1), t.most);
        let took: Vec<String> = self.took.iter().map(|[a, b, c]| [a, b, c].map(one).join(" ")).collect();
        [("at", format!("{:.2}", self.seconds())), ("paused", format!("{}", self.is_paused as u8)), ("took", took.join("\n"))].into()
    }

    fn set_value(&mut self, name: &str, text: &str) -> bool {
        match (name, text.trim().parse::<f32>()) {
            ("at", Ok(seconds)) if (0.0..LENGTH).contains(&seconds) => self.go_to(seconds),
            ("paused", Ok(n)) => self.is_paused = n != 0.0,
            _ => return false,
        }
        true
    }
}

flyback_app::app!(Shadows);
