//! The Vectrex of `crates/vectrex`: its controllers, what a cartridge is, and how its light becomes a picture.
//!
//! The machine runs as long as a picture of the TV set lasts, whatever the game does meanwhile: a game's own pictures are found again in
//! the strokes of the beam (`view.rs` there). So nothing here depends on the game's pace.

mod values;

use alloc::{boxed::Box, sync::Arc, vec::Vec};

use flyback_vectrex::beam::{PAGE, TALL, WIDE};
use flyback_vectrex::view::{ROWS, Tones, Turn, View};
use flyback_vectrex::{CLOCK, Hold, LARGEST, Vectrex as Core};

use crate::state::{self, Reader};
use crate::viewer::look::Screen;
use crate::{Crew, Error, Game, Input, Inside, Job, Machine, Memory, Mouse, Pad, Progress, Roms, System, Told, Video, Wish, sum};

/// The film for a cartridge that shows one (`film.rs` there), beside it: Sprite_tm's cartridge and VEXTREME want this name.
const FILM: &str = "vec.bin";

const STATE: &[u8; 4] = b"LBV1";

/// Places of `System::Vectrex.options()`.
const MODE: usize = 0;
const TOP: usize = 1;
const BEAM: usize = 2;
const GLOW: usize = 3;
const AFTERGLOW: usize = 4;
const FOIL: usize = 5;
const PEN: usize = 6;

/// The glass takes so much of the height: a TV set hides what is nearer to its edges.
const SEEN: f32 = 0.95;
/// Half of the beam's width in lines of an interlaced picture, where one that is narrower than two of them flickers, and in lines of another one.
const LACED: [f32; 3] = [1.6, 2.2, 3.0];
const PLAIN: [f32; 3] = [1.0, 1.25, 1.7];
const GLOWS: [f32; 3] = [0.0, 0.016, 0.05];
/// How much light is left when the beam has gone, and cycles until that is a third.
const AFTER: [(f32, f32); 3] = [(0.0, 30_000.0), (0.08, 30_000.0), (0.35, 55_000.0)];
/// Red, green and blue that a foil lets through; without one there is the light of the tube, which is a little blue.
const FOILS: [[f32; 3]; 7] = [[0.88, 0.96, 1.0], [0.16, 0.45, 1.0], [0.15, 1.0, 0.3], [1.0, 0.85, 0.12], [1.0, 0.42, 0.06], [1.0, 0.1, 0.07], [0.72, 0.25, 1.0]];

/// A mouse moves the pen by so many steps of the beam.
const MOVES: f32 = 70.0;

/// More keys for the first player's four buttons, from the left: a row for the left hand, and the digits.
const KEYS: [(u8, u8); 8] = [(0x04, 1), (0x16, 2), (0x07, 4), (0x09, 8), (0x1E, 1), (0x1F, 2), (0x20, 4), (0x21, 8)];

pub struct Vectrex {
    core: Core,
    id: u64,
    mode: u8,
    screen: Screen,
    view: View,
    tones: Arc<Tones>,
    /// Of a cycle, that the pictures were too short until now, in ticks of the screen.
    rest: u32,
    rate: u32,
    /// Where the light pen is.
    pen: Option<[f32; 2]>,
    /// From where on the film is being read.
    reads: Option<u32>,
}

/// Which of the four buttons in a row a pad holds: those for the thumb are the two on the right, which most games use most.
fn buttons(pad: Pad) -> u8 {
    [(Pad::WEST, 1), (Pad::NORTH, 2), (Pad::FIRE, 4), (Pad::EAST, 8)].iter().filter(|(from, _)| pad.has(*from)).fold(0, |all, (_, to)| all | to)
}

/// Who holds the pen has the console's buttons under the same hand: the third one chooses and moves things in the programs for it, the first one draws,
/// the second one draws a straight line.
fn clicked(mouse: Mouse) -> u8 {
    (mouse.left as u8) << 2 | mouse.right as u8 | (mouse.middle as u8) << 1
}

/// The stick itself, or a cross in its place: that pushes it to the end.
fn stick(pad: Pad, stick: [i8; 2]) -> [i8; 2] {
    if stick != [0; 2] {
        return stick;
    }
    let way = |less: Pad, more: Pad| 127 * (pad.has(more) as i8 - pad.has(less) as i8);
    [way(Pad::LEFT, Pad::RIGHT), way(Pad::DOWN, Pad::UP)]
}

/// The machine starts one that says who made it, by the first letters, and else its own game: nobody would know why.
fn check(cart: &[u8]) -> Result<(), Error> {
    const MADE: &[u8] = b"g GCE";
    let is_one = cart.starts_with(MADE) || cart.get(0x8000..).is_some_and(|upper| upper.starts_with(MADE));
    match cart.len() {
        0 => Err(Error::Game("the file is empty".into())),
        1..=LARGEST if is_one => Ok(()),
        1..=LARGEST => Err(Error::Game("this is no cartridge of a Vectrex".into())),
        _ => Err(Error::Game("a cartridge has 64 KB at most; vec.bin is a film for the one beside it".into())),
    }
}

impl Vectrex {
    pub fn load(game: &Game, roms: &Roms) -> Result<Self, Error> {
        let rom = &System::Vectrex.roms()[0];
        let bios = roms.get(rom).ok_or_else(|| Error::Roms(alloc::vec![rom]))?;
        let cart = game.data();
        if !game.name.is_empty() {
            check(cart)?;
        }
        let core = Core::new(bios, cart).map_err(Error::Game)?;
        let option = |i: usize| game.option(System::Vectrex, i);
        let mode = option(MODE) as u8;
        let screen = Screen::of(mode);
        // The picture of any mode is 4:3.
        let aspect = (3 * screen.width) as f32 / (4 * screen.height) as f32;
        let turn = [Turn::Upright, Turn::Left, Turn::Right][option(TOP).min(2)];
        // As high as the glass, or as wide as it: on its side the picture is as wide as the TV set is, and all of it is to be seen.
        let lines = SEEN * screen.height as f32 * if turn == Turn::Upright { 1.0 } else { (4.0 / 3.0f32).min(TALL / WIDE) };
        let view = View { width: screen.width, height: screen.height, aspect, turn, lines, beam: if screen.interlaced { LACED } else { PLAIN }[option(BEAM).min(2)], glow: GLOWS[option(GLOW).min(2)], after: AFTER[option(AFTERGLOW).min(2)] };
        let tones = Arc::new(Tones::new(FOILS[option(FOIL).min(FOILS.len() - 1)]));
        Ok(Self { core, id: sum(cart), mode, screen, view, tones, rest: 0, rate: 0, pen: (option(PEN) != 0).then_some([0.0; 2]), reads: None })
    }

    fn put(&self, out: &mut Vec<u8>) {
        out.extend(self.rest.to_le_bytes());
        self.pen.unwrap_or_default().iter().for_each(|v| out.extend((*v as i32).to_le_bytes()));
    }

    fn take(&mut self, r: &mut Reader) -> Result<(), Error> {
        let rest = r.number()?;
        let at = [r.number()? as i32, r.number()? as i32];
        // Another mode has other ticks: not a whole cycle of any.
        self.rest = rest.min(self.screen.clock - 1);
        self.pen = self.pen.map(|_| [(at[0] as f32).clamp(-WIDE, WIDE), (at[1] as f32).clamp(-TALL, TALL)]);
        Ok(())
    }
}

impl Machine for Vectrex {
    fn video(&self) -> Video {
        let Screen { width, height, clock, ticks, .. } = self.screen;
        Video { width, height, clock, ticks }
    }

    fn screen(&self) -> Option<&'static str> {
        crate::viewer::look::MODES.get(self.mode as usize).copied()
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        let keys = KEYS.iter().filter(|(key, _)| input.keys.has(*key)).fold(0, |all, (_, button)| all | button);
        let [first, second] = input.pads.map(buttons);
        let clicks = if self.pen.is_some() { clicked(input.mouse) } else { 0 };
        self.pen = self.pen.map(|[x, y]| {
            // As in a state: whole steps.
            let moved = |at: f32, by: i16, end: f32| ((at + by as f32 * MOVES).clamp(-end, end) as i32) as f32;
            [moved(x, input.mouse.x, WIDE), moved(y, input.mouse.y.saturating_neg(), TALL)]
        });
        self.core.hold(Hold { buttons: first | keys | clicks | second << 4, sticks: [0, 1].map(|i| stick(input.pads[i], input.sticks[i])), pen: self.pen });
        let ticks = self.screen.ticks as u64 * CLOCK as u64 + self.rest as u64;
        self.rest = (ticks % self.screen.clock as u64) as u32;
        self.core.run((ticks / self.screen.clock as u64) as u32, sound);
    }

    /// A single one is as much work as the whole picture before its lines are drawn: only for who really wants one.
    fn line(&self, y: usize, out: &mut [u32]) {
        self.view.plan(&self.core, &self.tones, self.pen).draw(y, &mut out[..self.view.width], &mut Vec::new());
    }

    fn whole(&self, out: &mut [u32], crew: &dyn Crew) {
        let plan = self.view.plan(&self.core, &self.tones, self.pen);
        let hands = crew.hands().clamp(1, 4);
        // In turns: what there is to draw is seldom the same above and below.
        let mut shares: [Vec<(usize, &mut [u32])>; 4] = Default::default();
        out.chunks_mut(self.view.width * ROWS).enumerate().for_each(|(i, rows)| shares[i % hands].push((i * ROWS, rows)));
        let mut work = shares.map(|share| {
            let plan = &plan;
            let mut share = share.into_iter();
            move || {
                let mut light = Vec::new();
                share.by_ref().for_each(|(top, rows)| plan.draw(top, rows, &mut light));
            }
        });
        let mut jobs: Vec<Job> = work.iter_mut().take(hands).map(|w| w as Job).collect();
        crew.work(&mut jobs);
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
        self.put(&mut out);
        self.core.save(&mut out);
        state::finish(out)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let mut r = Reader(state::open(state, STATE, self.id)?);
        let before = (self.rest, self.pen);
        self.take(&mut r)?;
        match self.core.restored(r.0) {
            Some(core) => self.core = core,
            None => {
                (self.rest, self.pen) = before;
                return Err(Error::State);
            }
        }
        self.core.set_sound_rate(self.rate);
        Ok(())
    }

    fn mark(&mut self, out: &mut Vec<u8>) -> bool {
        self.put(out);
        self.core.mark(out);
        true
    }

    fn memory(&mut self) -> Option<Memory<'_>> {
        let (words, touched) = self.core.memory();
        Some(Memory { words, touched, page: PAGE })
    }

    fn back_to(&mut self, mark: &[u8]) -> Result<(), Error> {
        let mut r = Reader(mark);
        self.take(&mut r)?;
        if self.core.back_to(r.0) { Ok(()) } else { Err(Error::State) }
    }

    fn wants(&mut self) -> Option<Wish> {
        let (from, len) = self.core.board.film.wants()?;
        self.reads = Some(from);
        Some(Wish::Read { file: FILM.into(), from: from as u64, len })
    }

    fn told(&mut self, answer: &Told) {
        if let Some(from) = self.reads.take() {
            self.core.board.film.told(from, if let Told::Read(data) = answer { Some(data) } else { None });
        }
    }

    fn inside(&mut self) -> &mut dyn Inside {
        self
    }

    fn copy(&self) -> Box<dyn Machine> {
        Box::new(Self { core: self.core.clone(), tones: self.tones.clone(), ..*self })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cross_is_a_stick_at_its_end() {
        assert_eq!(stick(Pad::UP_LEFT, [0; 2]), [-127, 127]);
        assert_eq!(stick(Pad::LEFT | Pad::RIGHT | Pad::DOWN, [0; 2]), [0, -127]);
        // One that is pushed a little counts as far as it is, whatever the directions say.
        assert_eq!(stick(Pad::RIGHT, [40, -3]), [40, -3]);
        assert_eq!(buttons(Pad::WEST | Pad::EAST | Pad::START), 9);
    }

    #[test]
    fn cartridges() {
        let mut cart = alloc::vec![0; 0x1_0000];
        assert!(check(&cart).is_err() && check(&[]).is_err());
        cart[0x8000..0x8005].copy_from_slice(b"g GCE");
        assert!(check(&cart).is_ok() && check(&cart[0x8000..]).is_ok());
        cart.push(0);
        assert!(check(&cart).is_err());
    }
}
