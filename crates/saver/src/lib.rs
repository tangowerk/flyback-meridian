//! The screen savers: a tube doesn't like the same letters for hours. Each picture is computed from its number alone, line by line, so that whoever
//! draws can stop after any line, and nothing has to be kept from one picture to the next. Plain computation, so that it runs on the PC too
//! (examples/render.rs).
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod bars;
mod clock;
mod lines;
mod name;
mod plasma;
mod stars;
mod stroke;

use alloc::vec::Vec;
use stroke::Stroke;

/// What can be set. The start screen is luneo-beam-intro's, black needs nobody.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Saver {
    Off,
    #[default]
    Intro,
    Black,
    Stars,
    Plasma,
    Bars,
    Name,
    Lines,
    Clock,
    /// One of those that move, and after a while another one.
    Random,
}

/// As they are typed, in the order of `Saver::ALL`.
pub const NAMES: [&str; Saver::ALL.len()] = ["off", "intro", "black", "stars", "plasma", "bars", "name", "lines", "clock", "random"];

/// Minutes without a key until it comes: at least, as usual, and at most.
pub const MINUTES: (u16, u16, u16) = (1, 10, 600);
/// How long each of those has that come by turns, in pictures: about five minutes.
pub const TURN: u32 = 15_000;
/// So many pictures it takes to come and to go.
const FADE: u32 = 40;

impl Saver {
    pub const ALL: [Self; 10] = [Self::Off, Self::Intro, Self::Black, Self::Stars, Self::Plasma, Self::Bars, Self::Name, Self::Lines, Self::Clock, Self::Random];
    const MOVE: [Self; 6] = [Self::Stars, Self::Plasma, Self::Bars, Self::Name, Self::Lines, Self::Clock];

    pub fn name(self) -> &'static str {
        NAMES[self as usize]
    }

    pub fn from_name(name: &str) -> Option<Self> {
        NAMES.iter().position(|n| *n == name).map(|i| Self::ALL[i])
    }

    /// Another one than `last`. Without the time of day there is no clock.
    pub fn any(seed: u32, last: Option<Self>, has_time: bool) -> Self {
        let all = Self::MOVE.into_iter().filter(|s| Some(*s) != last && (has_time || *s != Self::Clock));
        all.clone().nth(hash(seed) as usize % all.count().max(1)).unwrap_or(Self::Stars)
    }
}

/// The time of day where the screen is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Time {
    /// Since midnight.
    pub minutes: u16,
    /// Within the minute.
    pub ms: u16,
}

/// Which picture it is.
#[derive(Clone, Copy, Debug, Default)]
pub struct Moment {
    /// Pictures since it came.
    pub frame: u32,
    /// How many are still to come, if that is known: it goes as slowly as it came.
    pub left: Option<u32>,
    /// `None`: nobody has told this device.
    pub time: Option<Time>,
}

/// One saver at work: first `begin` a picture, then `draw` its lines.
pub struct Stage {
    pub saver: Saver,
    /// Of this time, so that no two are the same.
    seed: u32,
    screen: Screen,
    /// How bright the picture is, up to 1.
    light: f32,
    strokes: Vec<Stroke>,
    plasma: plasma::Plasma,
    bars: bars::Bars,
    name: name::Name,
}

/// The size in pixels, and what they are of the 1024 by 768 units that all is laid out in: those are as wide as high on a screen of 4:3.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Screen {
    size: (usize, usize),
    /// Units in a pixel, across and down.
    unit: (f32, f32),
}

const WIDE: f32 = 1024.0;
const HIGH: f32 = 768.0;

impl Stage {
    pub fn new(saver: Saver, seed: u32) -> Self {
        Self { saver, seed: hash(seed), screen: Screen::default(), light: 0.0, strokes: Vec::new(), plasma: Default::default(), bars: Default::default(), name: Default::default() }
    }

    /// The next picture, for a screen of this size.
    pub fn begin(&mut self, size: (usize, usize), moment: &Moment) {
        let size = (size.0.max(1), size.1.max(1));
        self.screen = Screen { size, unit: (WIDE / size.0 as f32, HIGH / size.1 as f32) };
        self.light = moment.frame.min(moment.left.unwrap_or(FADE)).min(FADE) as f32 / FADE as f32;
        self.strokes.clear();
        match self.saver {
            Saver::Off | Saver::Intro | Saver::Black | Saver::Random => (),
            Saver::Stars => stars::put(moment.frame, self.seed, &mut self.pen()),
            Saver::Lines => lines::put(moment.frame, self.seed, &mut self.pen()),
            Saver::Clock => clock::put(moment.frame, self.seed, moment.time, &mut self.pen()),
            Saver::Plasma => self.plasma.begin(size, moment.frame, self.seed, self.light),
            Saver::Bars => self.bars.begin(moment.frame, self.seed, self.light),
            Saver::Name => {
                self.name.begin(size, moment.frame, self.seed, self.light);
                self.name.sparks(&mut Pen { strokes: &mut self.strokes, screen: self.screen, light: self.light });
            }
        }
    }

    fn pen(&mut self) -> Pen<'_> {
        Pen { strokes: &mut self.strokes, screen: self.screen, light: self.light }
    }

    /// Line `y` of it, 0x00RRGGBB.
    pub fn draw(&self, y: usize, line: &mut [u32]) {
        match self.saver {
            Saver::Plasma => return self.plasma.draw(y, line),
            Saver::Bars => return self.bars.draw((y as f32 + 0.5) * self.screen.unit.1, line),
            _ => line.fill(0),
        }
        if self.saver == Saver::Name {
            self.name.draw(y, line);
        }
        for s in &self.strokes {
            s.draw(y as i32, self.screen, line);
        }
    }
}

/// Draws strokes of light, as the beam of a vector screen does.
struct Pen<'a> {
    strokes: &'a mut Vec<Stroke>,
    screen: Screen,
    light: f32,
}

impl Pen<'_> {
    /// From one place to another, so far to each side. It is never so thin that it would flicker in a picture of two fields.
    fn stroke(&mut self, from: (f32, f32), to: (f32, f32), radius: f32, colour: Colour) {
        let stroke = Stroke::new(from, to, radius.max(1.7 * self.screen.unit.1), colour.by(self.light).rgb(), self.screen);
        self.strokes.extend(stroke);
    }
}

/// Red, green and blue from 0 to 1.
#[derive(Clone, Copy, Debug)]
struct Colour([f32; 3]);

impl Colour {
    const WHITE: Self = Self([1.0; 3]);

    /// A round of colours, `at` in turns.
    fn hue(at: f32) -> Self {
        Self([0.25, 0.92, 0.58].map(|c| 0.5 + 0.5 * wave(at + c)))
    }

    fn by(self, light: f32) -> Self {
        Self(self.0.map(|c| c * light))
    }

    fn to(self, other: Self, part: f32) -> Self {
        Self(core::array::from_fn(|i| self.0[i] + (other.0[i] - self.0[i]) * part))
    }

    fn rgb(self) -> u32 {
        self.0.iter().fold(0, |all, c| all << 8 | (c * 255.0 + 0.5) as u32 & 0xFF)
    }
}

/// The sine of `x` turns, good to a thousandth.
fn wave(x: f32) -> f32 {
    let x = part(x);
    let x = if x > 0.5 { x - 1.0 } else { x };
    let y = x * (8.0 - 16.0 * x.abs());
    y + 0.225 * (y * y.abs() - y)
}

/// What is behind the point, also of a negative number.
fn part(x: f32) -> f32 {
    let x = x - x as i32 as f32;
    if x < 0.0 { x + 1.0 } else { x }
}

/// Where in a round of so many pictures: exact also after months.
fn round(frame: u32, period: u32) -> f32 {
    (frame % period) as f32 / period as f32
}

/// To and fro at an even pace, from 0 to 1.
fn swing(frame: u32, period: u32) -> f32 {
    1.0 - (2.0 * round(frame, period) - 1.0).abs()
}

/// Scattered, the same each time (the last steps of MurmurHash3).
fn hash(n: u32) -> u32 {
    let n = (n ^ n >> 16).wrapping_mul(0x85EB_CA6B);
    let n = (n ^ n >> 13).wrapping_mul(0xC2B2_AE35);
    n ^ n >> 16
}

/// One of many numbers from 0 to 1 that belong together.
fn dice(seed: u32, n: u32) -> f32 {
    (hash(seed.wrapping_add(n.wrapping_mul(0x9E37_79B9))) >> 12) as f32 / (1 << 20) as f32
}

/// The brighter of both, colour by colour: where two strokes meet nothing gets brighter than they are.
fn lighten(p: &mut u32, colour: u32, light: u32) {
    let of = |shift: u32| (*p >> shift & 255).max(((colour >> shift & 255) * light) >> 8) << shift;
    *p = of(16) | of(8) | of(0);
}

#[cfg(test)]
mod tests;
