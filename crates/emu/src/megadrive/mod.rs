//! The Mega Drive of `crates/megadrive`: which console a cartridge wants, controllers and keys, its sound, what is kept, and both widths of its picture in one.

mod values;

use core::mem::take;

use alloc::{boxed::Box, vec::Vec};

use flyback_megadrive::pad::{Device, buttons};
use flyback_megadrive::{LEFT, Lace, MegaDrive as Core, Region, WIDTH as DOTS};

use crate::neogeo::sound::{Rate, TAPS};
use crate::state::{self, Reader};
use crate::{Error, Field, Game, Input, Inside, Machine, Pad, Progress, System, Video, sum};

const STATE: &[u8; 4] = b"LBG1";
/// Of what the cartridge keeps.
const BATTERY: &[u8; 4] = b"LBGB";

/// Places of `System::MegaDrive.options()`.
const REGION: usize = 0;
const CONTROLLER: usize = 1;
const BORDER: usize = 2;
const SOUND: usize = 3;
const SPECKS: usize = 4;

/// Dots of a line. One of 320 has two of them for each of its own and one of 256 two and a half: both are as wide as on the real one, and a program that changes between them changes nothing for the TV set.
const WIDTH: usize = 2 * DOTS;
/// What is beside the picture on each side.
const SIDE: usize = 2 * LEFT;

#[derive(Clone)]
pub struct MegaDrive {
    core: Core,
    progress: Progress,
    id: u64,
    /// It has six buttons.
    six: bool,
    /// Nobody wants to see the colour around the picture.
    black: bool,
    /// A state was loaded: nobody knows whether it has the same in what is kept.
    loaded: bool,
    /// How often somebody has fetched that to keep it.
    fetched: u32,
    rate: u32,
    /// Its sound that isn't used up yet, and what makes the right number of samples of it.
    waits: Vec<[i16; 2]>,
    resampler: Rate,
}

/// What a player holds: A, B and C are the lower row from the left, and the other three are above them.
fn held(pad: Pad) -> u16 {
    let map = [
        (Pad::WEST, buttons::A), (Pad::FIRE, buttons::B), (Pad::EAST, buttons::C), (Pad::L, buttons::X), (Pad::NORTH, buttons::Y), (Pad::R, buttons::Z), (Pad::SELECT, buttons::MODE), (Pad::START, buttons::START),
        (Pad::UP, buttons::UP), (Pad::DOWN, buttons::DOWN), (Pad::LEFT, buttons::LEFT), (Pad::RIGHT, buttons::RIGHT),
    ];
    map.iter().filter(|(from, _)| pad.has(*from)).fold(0, |all, (_, to)| all | to)
}

/// More keys for the first player, by their places: below on the left A, B and C (Z, X and C of an American keyboard), above them X, Y and Z, Enter for Start, Tab or the right shift for Mode.
const KEYS: [(u8, u16); 10] = [
    (0x1D, buttons::A), (0x1B, buttons::B), (0x06, buttons::C), (0x2C, buttons::B), (0x04, buttons::X), (0x16, buttons::Y), (0x07, buttons::Z), (0x28, buttons::START), (0x2B, buttons::MODE), (0xE5, buttons::MODE),
];

/// The cross can't be pressed on two sides at once: games do strange things then.
fn possible(mut held: u16) -> u16 {
    for both in [buttons::UP | buttons::DOWN, buttons::LEFT | buttons::RIGHT] {
        if held & both == both {
            held &= !both;
        }
    }
    held
}

/// Half of each of two colours, as bright as a dot of a tube that is half the one and half the other.
fn between(a: u32, b: u32) -> u32 {
    if a == b {
        return a;
    }
    [16, 8, 0].into_iter().fold(0, |all, shift| {
        let (a, b) = (a >> shift & 0xFF, b >> shift & 0xFF);
        all | (a.max(b) - ((a.abs_diff(b) * 75) >> 8)) << shift
    })
}

impl MegaDrive {
    pub fn load(game: &Game, changes: Option<&[u8]>) -> Result<Self, Error> {
        let option = |i: usize| game.option(System::MegaDrive, i);
        let region = [None, Some(Region::Japan), Some(Region::America), Some(Region::Europe)][option(REGION).min(3)];
        let data = game.data();
        let mut core = Core::new(data, region).map_err(Error::Game)?;
        core.set_dull(option(SOUND) == 0);
        core.set_dots(option(SPECKS) == 0);
        let id = sum(data);
        if let Some(changes) = changes {
            let kept = state::open(changes, BATTERY, id).map_err(|_| Error::Changes)?;
            if !core.cart().set_battery(kept) {
                return Err(Error::Changes);
            }
        }
        let resampler = Rate::new(core.region().sound());
        Ok(Self { core, progress: Progress::Running, id, six: option(CONTROLLER) == 0, black: option(BORDER) == 1, loaded: false, fetched: 0, rate: 0, waits: Vec::new(), resampler })
    }

    fn changes(&self) -> Vec<u8> {
        let mut out = state::begin(BATTERY, self.id);
        out.extend(self.core.battery());
        state::finish(out)
    }
}

/// See [`crate::Emulator::changes_in`].
pub fn changes_in(state: &[u8]) -> Option<&[u8]> {
    let (size, rest) = state::peek(state, STATE)?.split_first_chunk::<4>()?;
    rest.get(..u32::from_le_bytes(*size) as usize).filter(|c| !c.is_empty())
}

impl Machine for MegaDrive {
    fn video(&self) -> Video {
        let region = self.core.region();
        Video { width: WIDTH, height: region.height(), clock: region.clock(), ticks: self.core.clocks_of_two() / 2 }
    }

    fn field(&self) -> Option<Field> {
        let (lace, second) = self.core.lace();
        (lace != Lace::No).then_some(if second { Field::Lower } else { Field::Upper })
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        let keys = KEYS.iter().filter(|(key, _)| input.keys.has(*key)).fold(0, |all, (_, button)| all | button);
        let [first, second] = input.pads.map(held);
        self.core.hold([first | keys, second].map(|held| if self.six { Device::Six(possible(held)) } else { Device::Three(possible(held)) }));
        self.core.run_picture(&mut self.waits);
        // A picture that is longer than usual: what is too much comes with the next ones. A mark has room for 255.
        let (Video { clock, ticks, .. }, (source, each)) = (self.video(), self.core.region().sound());
        let most = (source as u64 * ticks as u64 * 26 / 25 / (each as u64 * clock as u64)) as usize + TAPS;
        let later = self.waits.split_off(most.max(self.waits.len().saturating_sub(200)).min(self.waits.len()));
        self.resampler.make(&mut self.waits, self.rate, sound);
        self.waits.extend(later);
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        let out = &mut out[..WIDTH];
        let (dots, is_wide) = self.core.line(y);
        if is_wide {
            out.as_chunks_mut::<2>().0.iter_mut().zip(dots).for_each(|(two, dot)| *two = [*dot; 2]);
        } else {
            // The first dot of the picture is where it is in a wide one.
            out[0] = dots[2];
            out[691] = dots[LEFT + 266];
            for (five, two) in out[1..].as_chunks_mut::<5>().0.iter_mut().zip(dots[LEFT - 10..].as_chunks::<2>().0) {
                *five = [two[0], two[0], between(two[0], two[1]), two[1], two[1]];
            }
        }
        if self.black {
            let (above, lines) = self.core.picture();
            if (above..above + lines).contains(&y) {
                out[..SIDE].fill(0);
                out[WIDTH - SIDE..].fill(0);
            } else {
                out.fill(0);
            }
        }
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
        self.resampler.set(rate);
    }

    fn progress(&self) -> &Progress {
        &self.progress
    }

    fn save_state(&mut self) -> Vec<u8> {
        let mut out = state::begin(STATE, self.id);
        let changes = if self.has_disk() { self.changes() } else { Vec::new() };
        out.extend((changes.len() as u32).to_le_bytes());
        out.extend(changes);
        out.push(self.core.region() as u8);
        self.resampler.mark(&self.waits, &mut out);
        out.extend(self.core.save());
        state::finish(out)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let mut r = Reader(state::open(state, STATE, self.id)?);
        // Also in the machine: there only for those who can't load it.
        let size = r.number()? as usize;
        r.take(size)?;
        let region = [Region::Japan, Region::America, Region::Europe].into_iter().nth(r.byte()? as usize).ok_or(Error::State)?;
        let mut resampler = if region.sound() == self.core.region().sound() { self.resampler.clone() } else { Rate::new(region.sound()) };
        resampler.set(self.rate);
        let mut waits = Vec::new();
        resampler.back_to(&mut r, &mut waits)?;
        self.core = self.core.of(region).restored(r.0).ok_or(Error::State)?;
        (self.resampler, self.waits, self.loaded) = (resampler, waits, true);
        Ok(())
    }

    fn mark(&mut self, out: &mut Vec<u8>) -> bool {
        out.extend([self.core.cart().written as u8, self.loaded as u8]);
        out.extend(self.fetched.to_le_bytes());
        self.resampler.mark(&self.waits, out);
        self.core.save_into(out);
        true
    }

    fn back_to(&mut self, mark: &[u8]) -> Result<(), Error> {
        let mut r = Reader(mark);
        let (written, loaded) = (r.byte()? != 0, r.byte()? != 0);
        // What somebody has kept since then is of later.
        let later = r.number()? != self.fetched;
        let (mut resampler, mut waits) = (self.resampler.clone(), Vec::new());
        resampler.back_to(&mut r, &mut waits)?;
        self.core = self.core.restored(r.0).ok_or(Error::State)?;
        self.core.cart().written = written;
        (self.resampler, self.waits, self.loaded) = (resampler, waits, loaded | later);
        Ok(())
    }

    fn has_disk(&self) -> bool {
        !self.core.battery().is_empty()
    }

    fn save_changes(&mut self) -> Option<Vec<u8>> {
        let written = take(&mut self.core.cart().written) | take(&mut self.loaded);
        self.fetched = self.fetched.wrapping_add(written as u32);
        (written && self.has_disk()).then(|| self.changes())
    }

    fn inside(&mut self) -> &mut dyn Inside {
        self
    }

    fn copy(&self) -> Box<dyn Machine> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_controller_as_it_lies() {
        assert_eq!(possible(buttons::LEFT | buttons::RIGHT | buttons::UP | buttons::A), buttons::UP | buttons::A);
        assert_eq!([Pad::WEST, Pad::FIRE, Pad::EAST, Pad::L, Pad::NORTH, Pad::R].map(held), [buttons::A, buttons::B, buttons::C, buttons::X, buttons::Y, buttons::Z]);
    }

    #[test]
    fn halves_of_colours() {
        assert_eq!(between(0xFF_0080, 0xFF_0080), 0xFF_0080);
        assert_eq!(between(0xFF_0000, 0x00_00FF), 0xB5_00B5);
    }
}
