//! The NES of `crates/nes`: which console a game wants, its controllers, what the TV set shows of its picture, and the memory with the battery.

mod values;

use core::mem::take;

use alloc::{boxed::Box, sync::Arc, vec::Vec};

use flyback_nes::palette::{Look, colours};
use flyback_nes::{Config, Gun, HEIGHT, Nes as Core, Region, WIDTH, buttons, cart::Header};

use crate::state::{self, Reader};
use crate::{Error, Game, Input, Inside, Machine, Pad, Progress, System, Video, sum};

const STATE: &[u8; 4] = b"LBN1";
/// Of what the battery keeps.
const BATTERY: &[u8; 4] = b"LBNB";

/// Places of `System::Nes.options()`.
const REGION: usize = 0;
const PALETTE: usize = 1;
const OVERSCAN: usize = 2;
const SPRITE_LIMIT: usize = 3;
const SOUND: usize = 4;
const ZAPPER: usize = 5;

/// Lines and columns at the edges that a TV set of the time didn't show: some games leave there what isn't meant to be seen.
const EDGE: usize = 8;

#[derive(Clone)]
pub struct Nes {
    core: Core,
    id: u64,
    /// The game's file, and how the picture is made, if nobody has said which console it is: a state may be of another one, as the name of the file
    /// decides, which can be changed.
    free: Option<(Arc<[u8]>, Look)>,
    colours: Box<[u32; 512]>,
    /// Lines above and below, and columns at both sides, that are black.
    hidden: [usize; 2],
    /// A state was loaded: nobody knows whether it has the same in its battery's memory.
    loaded: bool,
    /// How often somebody has fetched that memory to keep it.
    fetched: u32,
    rate: u32,
    /// Where the light gun points to, if there is one instead of the second controller.
    gun: Option<(u8, u8)>,
}

/// The console by the name of the file, as collections have it: "Game (Europe).nes". The files themselves seldom say it.
pub(crate) fn by_name(name: &str) -> Region {
    const SLOW: [&str; 14] = ["europe", "e", "pal", "germany", "france", "spain", "italy", "sweden", "scandinavia", "netherlands", "uk", "united kingdom", "australia", "austria"];
    let words = name.split('(').skip(1).filter_map(|w| w.split(')').next()).flat_map(|w| w.split(',')).map(str::trim);
    let (mut slow, mut fast) = (false, false);
    for word in words {
        slow |= SLOW.iter().any(|s| s.eq_ignore_ascii_case(word));
        fast |= ["usa", "japan", "world", "u", "j", "ju", "w", "ntsc", "korea", "brazil"].iter().any(|s| s.eq_ignore_ascii_case(word));
    }
    if slow && !fast { Region::Pal } else { Region::Ntsc }
}

fn number(region: Region) -> u8 {
    match region {
        Region::Ntsc => 0,
        Region::Pal => 1,
        Region::Dendy => 2,
    }
}

/// What a player holds. The two buttons lie as on the real controller: B is the first one, A to the right of it.
fn held(pad: Pad) -> u8 {
    let map = [
        (Pad::EAST, buttons::A), (Pad::FIRE, buttons::B), (Pad::SELECT, buttons::SELECT), (Pad::START, buttons::START),
        (Pad::UP, buttons::UP), (Pad::DOWN, buttons::DOWN), (Pad::LEFT, buttons::LEFT), (Pad::RIGHT, buttons::RIGHT),
    ];
    map.iter().filter(|(from, _)| pad.has(*from)).fold(0, |all, (_, to)| all | to)
}

/// More keys for the first player: X or space for A, the key left of X for B, Enter for Start, Tab or the right shift for Select. The arrows and the keypad are its
/// controller already, before the machine hears of them.
const KEYS: [(u8, u8); 6] = [(0x1B, buttons::A), (0x2C, buttons::A), (0x1D, buttons::B), (0x28, buttons::START), (0x2B, buttons::SELECT), (0xE5, buttons::SELECT)];

/// The cross can't be pressed on two sides at once: games do strange things then.
fn possible(mut held: u8) -> u8 {
    for both in [buttons::UP | buttons::DOWN, buttons::LEFT | buttons::RIGHT] {
        if held & both == both {
            held &= !both;
        }
    }
    held
}

impl Nes {
    pub fn load(game: &Game, changes: Option<&[u8]>) -> Result<Self, Error> {
        let data = game.data();
        let header = Header::read(data).map_err(Error::Game)?;
        let option = |i: usize| game.option(System::Nes, i);
        let region = match option(REGION) {
            1 => Region::Ntsc,
            2 => Region::Pal,
            _ => header.region.unwrap_or_else(|| by_name(game.name)),
        };
        let config = Config { region, famicom: option(SOUND) != 0, all_sprites: option(SPRITE_LIMIT) != 0 };
        let mut core = Core::new(data, config).map_err(Error::Game)?;
        let id = sum(data);
        if let Some(changes) = changes {
            let kept = state::open(changes, BATTERY, id).map_err(|_| Error::Changes)?;
            if !core.cart.set_battery(kept) {
                return Err(Error::Changes);
            }
        }
        let look = if option(PALETTE) != 0 { Look::Warm } else { Look::Neutral };
        let free = (option(REGION) == 0).then(|| (data.into(), look));
        Ok(Self {
            core, id, free, colours: Box::new(colours(region, look)), hidden: [[0, 0], [EDGE, 0], [EDGE, EDGE]][option(OVERSCAN).min(2)], loaded: false, fetched: 0, rate: 0, gun: (option(ZAPPER) != 0).then_some(((WIDTH / 2) as u8, (HEIGHT / 2) as u8)),
        })
    }

    fn changes(&self) -> Vec<u8> {
        let mut out = state::begin(BATTERY, self.id);
        out.extend(self.core.cart.battery());
        state::finish(out)
    }
}

/// See [`crate::Emulator::changes_in`].
pub fn changes_in(state: &[u8]) -> Option<&[u8]> {
    let (size, rest) = state::peek(state, STATE)?.split_first_chunk::<4>()?;
    rest.get(..u32::from_le_bytes(*size) as usize).filter(|c| !c.is_empty())
}

impl Machine for Nes {
    fn video(&self) -> Video {
        let (ticks, clock) = self.core.config().region.picture();
        Video { width: WIDTH, height: HEIGHT, clock, ticks }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        let keys = KEYS.iter().filter(|(key, _)| input.keys.has(*key)).fold(0, |all, (_, button)| all | button);
        let [first, second] = input.pads.map(held);
        self.core.hold([possible(first | keys), possible(second)]);
        self.gun = self.gun.map(|(x, y)| {
            let moved = |at: u8, by: i16, size: usize| (at as i32 + by as i32).clamp(0, size as i32 - 1) as u8;
            (moved(x, input.mouse.x, WIDTH), moved(y, input.mouse.y, HEIGHT))
        });
        self.core.gun = self.gun.map(|at| Gun { at, pulled: input.mouse.left });
        self.core.run_picture(sound);
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        let [above, beside] = self.hidden;
        let out = &mut out[..WIDTH];
        if y < above || y >= HEIGHT - above {
            return out.fill(0);
        }
        let line = &self.core.ppu.frame[y * WIDTH..][..WIDTH];
        out.iter_mut().zip(line).for_each(|(out, colour)| *out = self.colours[*colour as usize & 511]);
        out[..beside].fill(0);
        out[WIDTH - beside..].fill(0);
        if let Some((x, middle)) = self.gun {
            // A cross with a hole, so that what is aimed at can be seen, light on dark and dark on light.
            let (x, far) = (x as usize, y.abs_diff(middle as usize));
            let arm = match far { 0 => 3..=6, 3..=6 => 0..=0, _ => return };
            for at in arm.flat_map(|by| [x.checked_sub(by), Some(x + by)]).flatten() {
                if let Some(dot) = out.get_mut(at) {
                    *dot = if *dot >> 8 & 0xFF > 0x80 { 0 } else { 0xFF_FFFF };
                }
            }
        }
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
        self.core.set_sound_rate(rate);
    }

    fn progress(&self) -> &Progress {
        &Progress::Running
    }

    fn save_state(&mut self) -> Vec<u8> {
        let mut out = state::begin(STATE, self.id);
        let changes = if self.has_disk() { self.changes() } else { Vec::new() };
        out.extend((changes.len() as u32).to_le_bytes());
        out.extend(changes);
        out.push(number(self.core.config().region));
        let (x, y) = self.gun.unwrap_or_default();
        out.extend([x, y]);
        out.extend(self.core.save());
        state::finish(out)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let mut r = Reader(state::open(state, STATE, self.id)?);
        // Also in the machine: there only for those who can't load it.
        let size = r.number()? as usize;
        r.take(size)?;
        let region = [Region::Ntsc, Region::Pal, Region::Dendy].into_iter().nth(r.byte()? as usize).ok_or(Error::State)?;
        let at = (r.byte()?, r.byte()?.min(HEIGHT as u8 - 1));
        if region == self.core.config().region {
            self.core = self.core.restored(r.0).ok_or(Error::State)?;
        } else {
            let (file, look) = self.free.as_ref().ok_or(Error::State)?;
            let other = Core::new(file, Config { region, ..self.core.config() }).map_err(|_| Error::State)?;
            self.core = other.restored(r.0).ok_or(Error::State)?;
            *self.colours = colours(region, *look);
        }
        self.gun = self.gun.map(|_| at);
        self.loaded = true;
        self.core.set_sound_rate(self.rate);
        Ok(())
    }

    fn mark(&mut self, out: &mut Vec<u8>) -> bool {
        let (x, y) = self.gun.unwrap_or_default();
        out.extend([x, y, self.core.cart.written as u8, self.loaded as u8]);
        out.extend(self.fetched.to_le_bytes());
        out.extend(self.core.save());
        true
    }

    fn back_to(&mut self, mark: &[u8]) -> Result<(), Error> {
        let mut r = Reader(mark);
        let (at, written, loaded) = ((r.byte()?, r.byte()?), r.byte()? != 0, r.byte()? != 0);
        // What somebody has kept since then is of later.
        let later = r.number()? != self.fetched;
        self.core = self.core.restored(r.0).ok_or(Error::State)?;
        self.core.cart.written = written;
        (self.gun, self.loaded) = (self.gun.map(|_| at), loaded | later);
        Ok(())
    }

    fn has_disk(&self) -> bool {
        !self.core.cart.battery().is_empty()
    }

    fn save_changes(&mut self) -> Option<Vec<u8>> {
        let written = take(&mut self.core.cart.written) | take(&mut self.loaded);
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
    fn consoles_by_name() {
        for (name, region) in [
            ("Game (Europe).nes", Region::Pal), ("Game (Europe) (Rev 1).nes", Region::Pal), ("Game (E) [!].nes", Region::Pal), ("Game (USA, Europe).nes", Region::Ntsc), ("Game (USA).nes", Region::Ntsc),
            ("Game (Japan) (En).nes", Region::Ntsc), ("Game.nes", Region::Ntsc), ("Game (Australia).nes", Region::Pal), ("A Tale of Europe.nes", Region::Ntsc), ("(", Region::Ntsc), ("Game (Spain) (En).nes", Region::Pal),
        ] {
            assert_eq!(by_name(name), region, "{name}");
        }
    }

    #[test]
    fn a_cross_has_two_directions_at_most() {
        assert_eq!(possible(buttons::LEFT | buttons::RIGHT | buttons::UP | buttons::A), buttons::UP | buttons::A);
        assert_eq!(held(Pad::FIRE | Pad::START | Pad::DOWN_LEFT), buttons::B | buttons::START | buttons::DOWN | buttons::LEFT);
        assert_eq!(held(Pad::EAST), buttons::A);
    }
}
