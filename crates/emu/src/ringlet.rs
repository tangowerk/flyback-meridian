//! The game of `crates/ringlet` as a guest.
//!
//! Its table of high scores is what others have on a disk: kept apart from the state, and it is the `memory` of its folder.

use alloc::{boxed::Box, sync::Arc, vec::Vec};

use luneo_beam_ringlet::{BACK, CLOCK, Canvas, DOWN, FIRE, Game, HEIGHT, Held, LEFT, RIGHT, TABLE, TICKS, Table, UP, WIDTH};

use crate::inside::{Value, Values};
use crate::state;
use crate::{Error, Input, Inside, Machine, Pad, Progress, Video};

const STATE: &[u8; 4] = b"RNG1";
const SCORES: &[u8; 4] = b"RNGB";
/// Of the table with its frame.
const KEPT: usize = 20 + TABLE;

#[derive(Clone)]
pub struct Ringlet {
    game: Game,
    /// Computed anew for every picture: a copy costs nothing.
    canvas: Arc<Canvas>,
    progress: Progress,
    rate: u32,
}

/// The table in a state.
pub fn changes_in(state: &[u8]) -> Option<&[u8]> {
    state::peek(state, STATE)?.get(..KEPT)
}

fn table(kept: &[u8]) -> Option<Table> {
    state::open(kept, SCORES, 0).ok()?.try_into().ok().map(Table)
}

/// The keys of a keyboard by their places, and what a remote sends.
fn held(input: &Input) -> Held {
    let keys = |all: &[u8]| all.iter().any(|k| input.keys.has(*k));
    let pads = |button| input.pads.iter().any(|p| p.has(button));
    let buttons = [
        (UP, pads(Pad::UP) || keys(&[0x52, 0x60])),
        (DOWN, pads(Pad::DOWN) || keys(&[0x51, 0x5A, 0x5D])),
        (LEFT, pads(Pad::LEFT) || keys(&[0x50, 0x5C])),
        (RIGHT, pads(Pad::RIGHT) || keys(&[0x4F, 0x5E])),
        // Enter, space, control, the Enter of the numbers, the button of a pointer; any button of a pad but SELECT.
        (FIRE, pads(Pad(0xF0 | Pad::START.0)) || keys(&[0x28, 0x2C, 0xE0, 0xE4, 0x58]) || input.mouse.left),
        (BACK, keys(&[0x29])),
    ];
    let letter = (0x04..=0x27).find(|k| input.keys.has(*k)).map(|k| match k {
        0x04..=0x1D => b'A' + k - 0x04,
        0x27 => b'0',
        _ => b'1' + k - 0x1E,
    });
    let letter = letter.or(input.keys.has(0x2A).then_some(8)).unwrap_or(0);
    Held { buttons: buttons.iter().filter(|b| b.1).map(|b| b.0).sum(), letter }
}

impl Ringlet {
    pub fn load(changes: Option<&[u8]>) -> Result<Self, Error> {
        let mut game = Game::new();
        if let Some(changes) = changes {
            game.table = table(changes).ok_or(Error::Changes)?;
        }
        Ok(Self { game, canvas: Arc::new(Canvas::new()), progress: Progress::Running, rate: 0 })
    }

    fn scores(&self) -> Vec<u8> {
        let mut out = state::begin(SCORES, 0);
        out.extend(self.game.table.0);
        state::finish(out)
    }

    fn draw(&mut self) {
        // One that a copy still shows stays as it is.
        if Arc::get_mut(&mut self.canvas).is_none() {
            self.canvas = Arc::new(Canvas::new());
        }
        if let Some(canvas) = Arc::get_mut(&mut self.canvas) {
            self.game.draw(canvas);
        }
    }
}

impl Machine for Ringlet {
    fn video(&self) -> Video {
        Video { width: WIDTH, height: HEIGHT, clock: CLOCK, ticks: TICKS }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        self.game.run(held(input), self.rate, sound);
        self.draw();
        if self.game.over {
            self.progress = Progress::Over;
        }
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        out[..WIDTH].copy_from_slice(&self.canvas.pixels[y * WIDTH..][..WIDTH]);
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
    }

    fn progress(&self) -> &Progress {
        &self.progress
    }

    fn save_state(&mut self) -> Vec<u8> {
        let mut out = state::begin(STATE, 0);
        out.extend(self.scores());
        self.game.save(&mut out);
        state::finish(out)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let (kept, rest) = state::open(state, STATE, 0)?.split_at_checked(KEPT).ok_or(Error::State)?;
        self.game = table(kept).and_then(|table| Game::load(rest, table)).ok_or(Error::State)?;
        self.game.altered = true;
        self.progress = Progress::Running;
        self.draw();
        Ok(())
    }

    fn has_disk(&self) -> bool {
        true
    }

    fn save_changes(&mut self) -> Option<Vec<u8>> {
        core::mem::take(&mut self.game.altered).then(|| self.scores())
    }

    fn inside(&mut self) -> &mut dyn Inside {
        self
    }

    fn screen(&self) -> Option<&'static str> {
        Some("240p60-320")
    }

    fn copy(&self) -> Box<dyn Machine> {
        Box::new(self.clone())
    }
}

impl Values for Ringlet {
    type Chips = Game;
    const FOLDERS: &'static [(&'static str, &'static [Value<Game>])] = &[(
        "game",
        &[
            // A new one begins there, with the points and lives of now.
            Value::new("level", 99, |g| g.world.now.level as u32, |g, v| g.jump(v as i32)),
            Value::new("lives", 9, |g| g.world.now.lives as u32, |g, v| g.world.now.lives = v.max(1) as i32),
            // 1: it plays by itself.
            Value::new("pilot", 1, |g| g.pilot as u32, |g, v| g.pilot = v as i32),
            Value::new("score", u16::MAX, |g| g.world.now.score as u32, |g, v| g.world.now.score = v as i32),
            Value::new("seed", u16::MAX, |g| g.seed & 0xFFFF, |g, v| g.seed = v as u32),
            // Pictures until the border is burnt.
            Value::new("time", 9999, |g| g.world.now.time.max(0) as u32, |g, v| g.world.now.time = v as i32),
        ],
    ), (
        "spark",
        &[
            Value::fixed("ring", |g| g.world.now.best as u32),
            // How long it can get, in pictures.
            Value::new("tail", 400, |g| g.world.now.length as u32, |g, v| g.world.now.length = v.max(30) as i32),
            Value::fixed("x", |g| g.world.now.x as u32 >> 8),
            Value::fixed("y", |g| g.world.now.y as u32 >> 8),
        ],
    )];
    const MEMORY: usize = TABLE;

    fn chips(&self) -> &Game {
        &self.game
    }

    fn chips_mut(&mut self) -> &mut Game {
        &mut self.game
    }

    fn look(&mut self, from: usize, out: &mut [u8]) {
        out.copy_from_slice(&self.game.table.0[from..][..out.len()]);
    }

    fn poke(&mut self, address: usize, value: u8) {
        self.game.table.0[address] = value;
        self.game.altered = true;
    }
}
