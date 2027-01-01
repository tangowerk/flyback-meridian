//! The Neo Geo of `crates/neogeo`: gets the game and the board's chips into memory, its controllers, its sound, and what its batteries keep.

mod loader;
pub(crate) mod sound;
mod values;

use alloc::{boxed::Box, format, string::{String, ToString}, sync::Arc, vec, vec::Vec};
use core::mem::take;

use luneo_beam_neogeo::board::{Bios, Held};
use luneo_beam_neogeo::cart::Cart;
use luneo_beam_neogeo::{CLOCK, HEIGHT, NeoGeo as Core, SOUND, TICKS, WIDTH};
use luneo_beam_term::font::{self, DOTS};

use crate::state::{self, Reader};
use crate::{Alone, Crew, Error, Game, Input, Inside, Machine, Pad, Progress, System, Told, Video, Wish};
use loader::Loader;
use sound::Rate;

const STATE: &[u8; 4] = b"LBG1";
const BATTERY: &[u8; 4] = b"LBGB";

/// The place of the option in the list.
const COUNTRY: usize = 0;

/// Buttons of the board from those of a controller.
const PAD: [(Pad, u8); 8] = [(Pad::UP, 1), (Pad::DOWN, 2), (Pad::LEFT, 4), (Pad::RIGHT, 8), (Pad::FIRE, 0x10), (Pad::EAST, 0x20), (Pad::WEST, 0x40), (Pad::NORTH, 0x80)];
/// Keys for the first player besides: the four left ones of the lowest row. Enter or 1 starts, 5 is a coin.
const KEYS: [(u8, u8); 4] = [(0x1D, 0x10), (0x1B, 0x20), (0x06, 0x40), (0x19, 0x80)];

pub struct NeoGeo {
    core: Core,
    /// Until the game is there.
    loader: Option<Box<Loader>>,
    progress: Progress,
    /// Of the chips in the .zip: whose states and batteries they are.
    sum: u64,
    /// What came with the game, until it is there.
    state: Option<Vec<u8>>,
    changes: Option<Vec<u8>>,
    clock_is_set: bool,
    /// How often somebody has kept what the batteries have.
    fetched: u32,
    rate: u32,
    resampler: Rate,
}

impl Clone for NeoGeo {
    /// Whoever copies one that is still loading gets one that never will be.
    fn clone(&self) -> Self {
        Self {
            core: self.core.clone(), loader: None, progress: self.progress.clone(), sum: self.sum, state: self.state.clone(), changes: self.changes.clone(), clock_is_set: self.clock_is_set, fetched: self.fetched, rate: self.rate, resampler: self.resampler.clone(),
        }
    }
}

/// Year since 1900, month and day of a day since 1970.
fn date(day: u64) -> [u8; 3] {
    let (mut left, mut year) = (day as u32, 70u32);
    let days = |year: u32| 365 + (year.is_multiple_of(4) && (!year.is_multiple_of(100) || year == 100)) as u32;
    while left >= days(year) && year < 199 {
        left -= days(year);
        year += 1;
    }
    let mut month = 1;
    for length in [31, days(year) - 337, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if left < length || month == 12 {
            break;
        }
        (left, month) = (left - length, month + 1);
    }
    [year as u8, month, left.min(30) as u8 + 1]
}

impl NeoGeo {
    pub fn load(game: &Game, changes: Option<&[u8]>) -> Result<Self, Error> {
        let country = game.option(System::NeoGeo, COUNTRY);
        Ok(Self {
            core: Core::new(Arc::new(Cart::default()), Arc::new(Bios::default())), loader: Some(Box::new(Loader::new(game.name, country))), progress: Progress::Starting, sum: 0, state: None, changes: changes.map(Vec::from), clock_is_set: false, fetched: 0, rate: 0,
            resampler: Rate::new(SOUND),
        })
    }

    fn begin(&mut self, loader: Loader) {
        self.sum = loader.sum;
        self.core = Core::new(Arc::new(loader.cart), Arc::new(loader.bios));
        self.progress = Progress::Running;
        if let Some(changes) = self.changes.take() {
            self.take_battery(&changes);
        }
        // One of a start from which nothing came has no game in it.
        if let Some(state) = self.state.take().filter(|s| state::open(s, STATE, 0).is_err())
            && let Err(why) = self.restore(&state)
        {
            // What was saved in the game is still good.
            changes_in(&state).inspect(|c| self.take_battery(c));
            self.progress = Progress::Failed(format!("Begins anew: {why}"));
        }
    }

    fn take_battery(&mut self, changes: &[u8]) {
        let board = &mut self.core.board;
        let size = 2 * board.battery.len();
        if let Some((battery, card)) = state::open(changes, BATTERY, self.sum).ok().and_then(|c| c.split_at_checked(size)).filter(|c| c.1.len() == board.card.len()) {
            board.battery.iter_mut().zip(battery.as_chunks::<2>().0).for_each(|(w, b)| *w = u16::from_le_bytes(*b));
            board.card.copy_from_slice(card);
        }
    }

    fn changes(&self) -> Vec<u8> {
        let mut out = state::begin(BATTERY, self.sum);
        out.extend(self.core.board.battery.iter().flat_map(|w| w.to_le_bytes()));
        out.extend(&self.core.board.card);
        state::finish(out)
    }

    fn restore(&mut self, state: &[u8]) -> Result<(), Error> {
        let mut r = Reader(state::open(state, STATE, self.sum)?);
        let size = r.number()? as usize;
        r.take(size)?;
        self.core = self.core.restored(r.0).ok_or(Error::State)?;
        self.core.board.written = true;
        Ok(())
    }

    fn held(input: &Input) -> Held {
        let pads = input.pads.map(|pad| PAD.iter().filter(|(from, _)| pad.has(*from)).fold(0, |all, (_, bit)| all | bit));
        let keys = KEYS.iter().filter(|(key, _)| input.keys.has(*key)).fold(0, |all, (_, bit)| all | bit);
        let [first, second] = input.pads;
        // A cross can't be pressed on two sides at once.
        let possible = |held: u8| [3, 12].iter().fold(held, |held, both| if held & both == *both { held & !both } else { held });
        let start = first.has(Pad::START) || input.keys.has(0x28) || input.keys.has(0x1E);
        let coin = first.has(Pad::SELECT) || input.keys.has(0x22);
        Held { pads: [possible(pads[0] | keys), possible(pads[1])], buttons: start as u8 | (second.has(Pad::START) as u8) << 2, coins: coin as u8 | (second.has(Pad::SELECT) as u8) << 1 }
    }

    /// How far it is with loading, or why it isn't.
    fn page(&mut self) {
        let part = self.loader.as_ref().map_or(0, |l| l.part()) as usize;
        let frame = &mut self.core.board.video.frame;
        frame.fill(0);
        let failed = match &self.progress {
            Progress::Failed(why) => Some(why.as_str()),
            _ => None,
        };
        match failed {
            None => {
                write(frame, 96, "NEO GEO", 0xF4_F4F0);
                for y in 116..120 {
                    let line = &mut frame[y * WIDTH + 60..][..200];
                    line.fill(0x30_3030);
                    line[..part * 200 / 256].fill(0xFF_B030);
                }
            }
            Some(why) => {
                let mut lines = vec![String::new()];
                for word in why.split(' ') {
                    if lines.last().is_some_and(|l| l.len() + word.len() > 34) {
                        lines.push(String::new());
                    }
                    if let Some(line) = lines.last_mut() {
                        *line += if line.is_empty() { "" } else { " " };
                        *line += word;
                    }
                }
                lines.iter().enumerate().for_each(|(i, line)| write(frame, 80 + i * 12, line, 0xF4_F4F0));
            }
        }
    }
}

/// In the middle of a line of the picture.
fn write(frame: &mut [u32], y: usize, text: &str, colour: u32) {
    let letters = font::wide();
    let left = (WIDTH - (text.chars().count() * DOTS).min(WIDTH)) / 2;
    for (i, c) in text.chars().take(WIDTH / DOTS).enumerate() {
        for (row, bits) in letters[font::index(c) as usize].iter().enumerate() {
            for bit in (0..DOTS).filter(|b| bits >> b & 1 != 0) {
                if let Some(dot) = frame.get_mut((y + row) * WIDTH + left + i * DOTS + bit) {
                    *dot = colour;
                }
            }
        }
    }
}

/// See [`crate::Emulator::changes_in`].
pub fn changes_in(state: &[u8]) -> Option<&[u8]> {
    let (size, rest) = state::peek(state, STATE)?.split_first_chunk::<4>()?;
    rest.get(..u32::from_le_bytes(*size) as usize).filter(|c| !c.is_empty())
}

impl Machine for NeoGeo {
    fn video(&self) -> Video {
        Video { width: WIDTH, height: HEIGHT, clock: CLOCK, ticks: TICKS }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        self.run_frame_with(input, sound, &Alone);
    }

    /// Most of the picture is drawn when it is over, by all.
    fn run_frame_with(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>, crew: &dyn Crew) {
        if let Some(loader) = &mut self.loader {
            match loader.step() {
                Ok(false) => self.page(),
                Ok(true) => {
                    if let Some(loader) = self.loader.take() {
                        self.begin(*loader);
                    }
                }
                Err(why) => {
                    (self.loader, self.progress) = (None, Progress::Failed(why));
                    self.page();
                }
            }
        } else if self.core.board.cart.sound.is_empty() {
            // Nothing came of it: the page stays.
            return;
        } else {
            self.core.run_picture_with(Self::held(input), &mut |jobs| crew.work(jobs));
        }
        self.resampler.make(&mut self.core.board.sound.out, self.rate, sound);
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        out[..WIDTH].copy_from_slice(&self.core.board.video.frame[y * WIDTH..][..WIDTH]);
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
    }

    fn progress(&self) -> &Progress {
        &self.progress
    }

    fn save_state(&mut self) -> Vec<u8> {
        // As long as the game isn't there, nothing of before is lost.
        if let Some(state) = &self.state {
            return state.clone();
        }
        let mut out = state::begin(STATE, self.sum);
        let changes = self.changes();
        out.extend((changes.len() as u32).to_le_bytes());
        out.extend(changes);
        state::finish(self.core.save(out))
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        if self.loader.is_none() {
            return self.restore(state);
        }
        state::peek(state, STATE).ok_or(Error::State)?;
        self.state = Some(state.to_vec());
        Ok(())
    }

    fn mark(&mut self, out: &mut Vec<u8>) -> bool {
        if self.loader.is_some() || self.core.board.cart.sound.is_empty() {
            return false;
        }
        out.push(self.core.board.written as u8);
        out.extend(self.fetched.to_le_bytes());
        self.resampler.mark(&self.core.board.sound.out, out);
        *out = self.core.save(take(out));
        true
    }

    fn back_to(&mut self, mark: &[u8]) -> Result<(), Error> {
        let mut r = Reader(mark);
        let written = r.byte()? != 0;
        // What somebody has kept since then is of later.
        let later = r.number()? != self.fetched;
        self.resampler.back_to(&mut r, &mut self.core.board.sound.out)?;
        self.core.back_to(r.0).then_some(()).ok_or(Error::State)?;
        self.core.board.written = written | later;
        Ok(())
    }

    fn has_disk(&self) -> bool {
        self.loader.is_none()
    }

    fn save_changes(&mut self) -> Option<Vec<u8>> {
        let written = take(&mut self.core.board.written);
        self.fetched = self.fetched.wrapping_add(written as u32);
        written.then(|| self.changes())
    }

    fn inside(&mut self) -> &mut dyn Inside {
        self
    }

    fn wants(&mut self) -> Option<Wish> {
        match &mut self.loader {
            Some(loader) => loader.wants(),
            None if !self.clock_is_set => Some(Wish::Time),
            None => None,
        }
    }

    fn told(&mut self, answer: &Told) {
        if let Told::Time { now, zone } = answer {
            self.clock_is_set = true;
            if *now > 0 {
                let now = now.saturating_add_signed(*zone as i64);
                let ([year, month, day], time) = (date(now / 86_400), now % 86_400);
                self.core.board.clock.time = [(time % 60) as u8, (time / 60 % 60) as u8, (time / 3600) as u8, day, month, year];
            }
        }
        if let Some(loader) = &mut self.loader
            && let Err(why) = loader.told(answer)
        {
            (self.loader, self.progress) = (None, Progress::Failed(why.to_string()));
            self.page();
        }
    }

    fn copy(&self) -> Box<dyn Machine> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_have_dates() {
        for (day, want) in [(0, [70, 1, 1]), (59, [70, 3, 1]), (789, [72, 2, 29]), (10_957, [100, 1, 1]), (11_016, [100, 2, 29]), (20_816, [126, 12, 29]), (20_818, [126, 12, 31])] {
            assert_eq!(date(day), want, "{day}");
        }
    }
}
