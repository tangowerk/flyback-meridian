//! The Super Nintendo of `crates/snes`: which console a cartridge wants, controllers and the mouse, its sound, and the memory with the battery.

mod values;

use core::mem::take;

use alloc::{boxed::Box, format, sync::Arc, vec::Vec};

use flyback_snes::cart::Chip;
use flyback_snes::pad::{Device, buttons};
use flyback_snes::{HEIGHT, Region, SOUND, Snes as Core, WIDTH};

use crate::neogeo::sound::{Rate, TAPS};
use crate::state::{self, Reader};
use crate::{Error, Field, Game, Input, Inside, Machine, Pad, Progress, System, Told, Video, Wish, sum};
use crate::wish::MOST;

const STATE: &[u8; 4] = b"LBS1";
/// Of what the battery keeps.
const BATTERY: &[u8; 4] = b"LBSB";

/// Of the large chips, which have the memory with the battery themselves.
const CHIP_MEMORY: usize = 4096;

/// Places of `System::Snes.options()`.
const REGION: usize = 0;
const MOUSE: usize = 1;

/// Where people put the programs of chips.
const FOLDER: &str = "/roms/snes";

/// A chip's program is read before the game starts.
#[derive(Clone)]
struct Asks {
    chip: Chip,
    /// The other names that it may have.
    others: &'static [&'static str],
    file: &'static str,
    data: Vec<u8>,
    /// What its battery kept, if the memory for that is in the chip itself.
    kept: Option<Vec<u8>>,
    /// A state that came meanwhile.
    state: Option<Vec<u8>>,
}

#[derive(Clone)]
pub struct Snes {
    core: Core,
    progress: Progress,
    asks: Option<Asks>,
    /// The program of its chip, for a state of the other console.
    program: Option<Arc<[u8]>>,
    id: u64,
    /// The cartridge's file, if nobody has said which console it is: a state may be of another one.
    free: Option<Arc<[u8]>>,
    /// The socket with the mouse.
    mouse: Option<usize>,
    /// The cartridge's clock, if it has one, knows the time of the day.
    timed: bool,
    /// A state was loaded: nobody knows whether it has the same in its battery's memory.
    loaded: bool,
    /// How often somebody has fetched that memory to keep it.
    fetched: u32,
    rate: u32,
    /// Its sound that isn't used up yet, and what makes the right number of samples of it.
    waits: Vec<[i16; 2]>,
    resampler: Rate,
}

/// What a player holds. The four buttons lie as on the real controller.
fn held(pad: Pad) -> u16 {
    let map = [
        (Pad::FIRE, buttons::B), (Pad::EAST, buttons::A), (Pad::WEST, buttons::Y), (Pad::NORTH, buttons::X), (Pad::L, buttons::L), (Pad::R, buttons::R), (Pad::SELECT, buttons::SELECT), (Pad::START, buttons::START),
        (Pad::UP, buttons::UP), (Pad::DOWN, buttons::DOWN), (Pad::LEFT, buttons::LEFT), (Pad::RIGHT, buttons::RIGHT),
    ];
    map.iter().filter(|(from, _)| pad.has(*from)).fold(0, |all, (_, to)| all | to)
}

/// More keys for the first player, by their places: below on the left Y, B and A (Z, X and C of an American keyboard), above them X (S), L and R at A and D, Enter for Start, Tab or the right shift for Select.
/// The arrows and the keypad are its controller already, before the machine hears of them.
const KEYS: [(u8, u16); 10] = [
    (0x1D, buttons::Y), (0x1B, buttons::B), (0x2C, buttons::B), (0x06, buttons::A), (0x16, buttons::X), (0x04, buttons::L), (0x07, buttons::R), (0x28, buttons::START), (0x2B, buttons::SELECT), (0xE5, buttons::SELECT),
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

impl Snes {
    pub fn load(game: &Game, changes: Option<&[u8]>) -> Result<Self, Error> {
        let data = game.data();
        let option = |i: usize| game.option(System::Snes, i);
        let region = [None, Some(Region::Ntsc), Some(Region::Pal)][option(REGION).min(2)];
        let mut core = Core::new(data, region).map_err(Error::Game)?;
        let (id, chip) = (sum(data), core.cart().header.chip);
        let mut waits = None;
        if let Some(changes) = changes {
            let kept = state::open(changes, BATTERY, id).map_err(|_| Error::Changes)?;
            if matches!(chip, Chip::St(_)) && kept.len() == CHIP_MEMORY {
                waits = Some(kept.to_vec());
            } else if !core.set_battery(kept) {
                return Err(Error::Changes);
            }
        }
        let free = region.is_none().then(|| data.into());
        let timed = !core.has_clock();
        let asks = chip.file().map(|(file, size)| Asks { chip, others: if file == "dsp1b.rom" { &["dsp1.rom", "dsp1a.rom"] } else { &[] }, file, data: Vec::with_capacity(size), kept: waits, state: None });
        let progress = if asks.is_some() { Progress::Starting } else { Progress::Running };
        Ok(Self { core, progress, asks, program: None, id, free, mouse: option(MOUSE).checked_sub(1).map(|n| n & 1), timed, loaded: false, fetched: 0, rate: 0, waits: Vec::new(), resampler: Rate::new((SOUND, 1)) })
    }

    /// One file is read, or isn't there.
    fn asked(&mut self, answer: &Told) {
        let Some(asks) = &mut self.asks else { return };
        let size = asks.chip.file().map_or(0, |(_, size)| size);
        match answer {
            Told::Read(data) if data.len() == MOST.min(size - asks.data.len().min(size)) && !data.is_empty() => {
                asks.data.extend_from_slice(data);
                if asks.data.len() < size {
                    return;
                }
                if self.core.set_program(&asks.data) {
                    self.program = Some(asks.data[..].into());
                    self.progress = Progress::Running;
                    if let Some(kept) = &asks.kept {
                        self.core.set_battery(kept);
                    }
                    // One that doesn't fit is the same as none: there was nothing else that it could have been told.
                    if let Some(state) = self.asks.take().and_then(|a| a.state) {
                        _ = self.load_state(&state);
                    }
                    return;
                }
            }
            Told::Read(_) | Told::Failed(_) => {}
            _ => return,
        }
        // Not this one.
        if let Some((next, others)) = asks.others.split_first() {
            (asks.file, asks.others, asks.data) = (next, others, Vec::new());
        } else {
            self.progress = Progress::Failed(asks.chip.why(""));
            self.asks = None;
        }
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

impl Machine for Snes {
    fn video(&self) -> Video {
        let (ticks, clock) = self.core.region().picture(self.core.shown().0);
        Video { width: WIDTH, height: HEIGHT, clock, ticks }
    }

    fn field(&self) -> Option<Field> {
        let (interlaced, second, _) = self.core.shown();
        interlaced.then_some(if second { Field::Lower } else { Field::Upper })
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        if self.progress != Progress::Running {
            return;
        }
        let keys = KEYS.iter().filter(|(key, _)| input.keys.has(*key)).fold(0, |all, (_, button)| all | button);
        let [first, second] = input.pads.map(held);
        let mut devices = [Device::Pad(possible(first | keys)), Device::Pad(possible(second))];
        if let Some(socket) = self.mouse {
            if socket == 0 {
                devices[1] = Device::Pad(possible(first | second | keys));
            }
            devices[socket] = Device::Mouse { x: input.mouse.x, y: input.mouse.y, left: input.mouse.left, right: input.mouse.right };
        }
        self.core.hold(devices);
        self.core.run_picture(&mut self.waits);
        // The one picture in which a program changes its height is longer: what is too much comes with the next ones. A mark has room for 255.
        let Video { clock, ticks, .. } = self.video();
        let most = (SOUND as u64 * ticks as u64 * 26 / 25 / clock as u64) as usize + TAPS;
        let later = self.waits.split_off(most.max(self.waits.len().saturating_sub(200)).min(self.waits.len()));
        self.resampler.make(&mut self.waits, self.rate, sound);
        self.waits.extend(later);
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        self.core.line(y, &mut out[..WIDTH]);
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
        self.resampler.set(rate);
    }

    fn progress(&self) -> &Progress {
        &self.progress
    }

    fn save_state(&mut self) -> Vec<u8> {
        // As long as the game hasn't begun, nothing of before is lost.
        if let Some(state) = self.asks.as_ref().and_then(|a| a.state.as_ref()) {
            return state.clone();
        }
        let mut out = state::begin(STATE, self.id);
        let changes = if self.has_disk() { self.changes() } else { Vec::new() };
        out.extend((changes.len() as u32).to_le_bytes());
        out.extend(changes);
        out.push((self.core.region() == Region::Pal) as u8);
        self.resampler.mark(&self.waits, &mut out);
        out.extend(self.core.save());
        state::finish(out)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        if let Some(asks) = &mut self.asks {
            state::open(state, STATE, self.id)?;
            asks.state = Some(state.to_vec());
            return Ok(());
        }
        let mut r = Reader(state::open(state, STATE, self.id)?);
        // Also in the machine: there only for those who can't load it.
        let size = r.number()? as usize;
        r.take(size)?;
        let region = [Region::Ntsc, Region::Pal].into_iter().nth(r.byte()? as usize).ok_or(Error::State)?;
        let (mut resampler, mut waits) = (self.resampler.clone(), Vec::new());
        resampler.back_to(&mut r, &mut waits)?;
        let new = if region == self.core.region() {
            self.core.restored(r.0)
        } else {
            let file = self.free.as_ref().ok_or(Error::State)?;
            let mut other = Core::new(file, Some(region)).map_err(|_| Error::State)?;
            if let Some(program) = &self.program {
                other.set_program(program);
            }
            other.restored(r.0)
        };
        self.core = new.ok_or(Error::State)?;
        (self.resampler, self.waits, self.loaded) = (resampler, waits, true);
        // The state's time is over.
        self.timed = !self.core.has_clock();
        Ok(())
    }

    fn mark(&mut self, out: &mut Vec<u8>) -> bool {
        if self.progress != Progress::Running {
            return false;
        }
        out.extend([*self.core.written() as u8, self.loaded as u8]);
        out.extend(self.fetched.to_le_bytes());
        self.resampler.mark(&self.waits, out);
        out.extend(self.core.save());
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
        *self.core.written() = written;
        (self.resampler, self.waits, self.loaded) = (resampler, waits, loaded | later);
        Ok(())
    }

    fn has_disk(&self) -> bool {
        !self.core.battery().is_empty()
    }

    fn save_changes(&mut self) -> Option<Vec<u8>> {
        let written = take(self.core.written()) | take(&mut self.loaded);
        self.fetched = self.fetched.wrapping_add(written as u32);
        (written && self.has_disk()).then(|| self.changes())
    }

    fn inside(&mut self) -> &mut dyn Inside {
        self
    }

    fn wants(&mut self) -> Option<Wish> {
        let Some(asks) = &self.asks else { return (!self.timed).then_some(Wish::Time) };
        let size = asks.chip.file()?.1;
        Some(Wish::Read { file: format!("{FOLDER}/{}", asks.file), from: asks.data.len() as u64, len: MOST.min(size - asks.data.len().min(size)) })
    }

    fn told(&mut self, answer: &Told) {
        if let Told::Time { now, zone } = answer {
            self.timed = true;
            // 0: nobody knows.
            if *now > 0 {
                self.core.tell(now.saturating_add_signed(*zone as i64));
            }
        }
        self.asked(answer);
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
        assert_eq!(held(Pad::FIRE | Pad::START | Pad::DOWN_LEFT), buttons::B | buttons::START | buttons::DOWN | buttons::LEFT);
        assert_eq!([Pad::EAST, Pad::WEST, Pad::NORTH, Pad::L, Pad::R].map(held), [buttons::A, buttons::Y, buttons::X, buttons::L, buttons::R]);
    }
}
