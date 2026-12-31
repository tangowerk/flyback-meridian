//! From the numbers of the program to light: the converter with its switch, the two integrators that move the beam, and what lags behind.
//!
//! There are no lines in this machine. A program lays a voltage at each of two integrators, lets them run for some cycles, and the beam moves
//! as far as they come. All that makes its pictures look as they do follows from the parts on the board, whose values are here: lines whose beginning is
//! brighter, because the beam is on before it moves; text that leans, because an integrator is never quite still; corners that aren't sharp.
//!
//! Voltages are in steps of the converter (128 are about 3.3 V), places in steps times cycles: as far as the beam goes with 1 step in 1 cycle.

use alloc::{vec, vec::Vec};

use crate::state::{Keep, Keeper, kept};

/// Half of the glass, upwards and sideways: a tube of 9 inches, standing.
pub const TALL: f32 = 20_500.0;
pub const WIDE: f32 = 16_500.0;

/// The switch has about 125 ohms and the capacitors behind it 10 nF: 1.9 cycles.
const HOLDS: f32 = 0.41;
/// A stick is a resistor of 100 k and takes longer to reach the comparator.
const POT: f32 = 0.05;
/// 10 k and 10 nF: with 1 step at the input it is 1 step further after 150 cycles.
const CYCLES: f32 = 150.0;
/// The amplifiers can't come nearer to their 5 V.
const RAIL: f32 = 23_100.0;
/// 220 ohms and a switch empty the capacitors when the beam is called back: 6.7 cycles.
const HOME: f32 = 0.861;
/// What is left of the trim against drift, in steps: about a millimetre in a picture.
const DRIFT: [f32; 2] = [0.034, -0.012];
/// The switches in front of the integrators open more slowly than they close: how much of the first cycles after it still counts.
const LATE: [f32; 2] = [1.0, 0.3];

/// Cycles until the amplifiers of the coils follow, and how they come to the new place.
const DELAY: usize = 6;
const FOLLOWS: f32 = 0.34;

/// The grid is dark below this voltage. Above it the light grows faster than the voltage.
const DARK: f32 = 10.0;

/// Where the beam went while it was on, evenly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stroke {
    pub from: [i16; 2],
    pub to: [i16; 2],
    /// In each cycle; 0x4000 is as much as there can be.
    pub light: u16,
    pub cycles: u16,
    /// When it was over.
    pub at: u32,
}
kept!(Stroke { from to light cycles at });

pub const LIGHT: f32 = 16_384.0;
/// More strokes than any game draws in the time that they are remembered.
pub const MOST: usize = 1 << 14;
/// So far may a place be from where the beam was, to make one stroke out of many cycles: a sixth of a line on the TV set.
const NEAR: f32 = 12.0;
const LONGEST: u16 = 2000;

/// The strokes of the last moment. A new one goes where the oldest one was, so that what stays is at the same place.
#[derive(Clone, Debug)]
pub struct Trail {
    strokes: Vec<Stroke>,
    next: u32,
    len: u32,
}

impl Trail {
    fn new() -> Self {
        Self { strokes: vec![Stroke::default(); MOST], next: 0, len: 0 }
    }

    fn push(&mut self, stroke: Stroke) {
        self.strokes[self.next as usize % MOST] = stroke;
        self.next = (self.next + 1) % MOST as u32;
        self.len = (self.len + 1).min(MOST as u32);
    }

    fn oldest(&self) -> usize {
        self.next as usize + MOST - self.len as usize
    }

    /// From the oldest one on.
    pub fn iter(&self) -> impl Iterator<Item = &Stroke> {
        (0..self.len as usize).map(move |i| &self.strokes[(self.oldest() + i) % MOST])
    }

    pub(crate) fn forget(&mut self, now: u32, age: u32) {
        while self.len > 0 && now.wrapping_sub(self.strokes[self.oldest() % MOST].at) > age {
            self.len -= 1;
        }
    }

    /// Only those that count, from the first place on.
    pub(crate) fn keep(&mut self, k: &mut Keeper) {
        let mut len = self.len;
        len.keep(k);
        if let Keeper::Out(_) = k {
            let at = self.oldest();
            (0..len as usize).for_each(|i| self.strokes[(at + i) % MOST].keep(k));
            return;
        }
        k.refuse_if(len as usize > MOST);
        let len = len.min(MOST as u32);
        self.strokes[..len as usize].iter_mut().for_each(|s| s.keep(k));
        (self.next, self.len) = (len % MOST as u32, len);
    }

    /// All of them at their places, for one that comes soon.
    pub(crate) fn keep_places(&mut self, k: &mut Keeper) {
        self.next.keep(k);
        self.len.keep(k);
        k.refuse_if(self.next as usize >= MOST || self.len as usize > MOST);
        self.strokes.iter_mut().for_each(|s| s.keep(k));
    }
}

/// A stroke that still grows.
#[derive(Clone, Debug, Default)]
struct Pen {
    from: [f32; 2],
    to: [f32; 2],
    light: u16,
    cycles: u16,
    /// Between which speeds it was near enough everywhere.
    least: [f32; 2],
    most: [f32; 2],
}
kept!(Pen { from to light cycles least most });

#[derive(Clone, Debug)]
pub struct Beam {
    /// What the capacitors behind the switch hold: Y, the middle, how bright, and the stick that is asked for.
    y: f32,
    middle: f32,
    bright: f32,
    pot: f32,
    /// The two integrators.
    at: [f32; 2],
    /// Cycles since the ramp and the way home were switched off.
    ramp_off: u8,
    home_off: u8,
    /// Where the beam will be, and where it is.
    ahead: [[f32; 2]; DELAY],
    next: u8,
    is: [f32; 2],
    pen: Pen,
    /// The voltage for which `light` was calculated.
    seen: f32,
    light: u16,
}
kept!(Beam { y middle bright pot at ramp_off home_off ahead next is pen seen light });

/// What is at the parts of the board in a cycle.
#[derive(Clone, Copy, Debug)]
pub struct Pins {
    pub dac: i8,
    /// Port B of the 6522.
    pub b: u8,
    /// The beam is called to the middle.
    pub home: bool,
    pub on: bool,
    /// The four sticks, in steps of the converter.
    pub pots: [f32; 4],
}

impl Beam {
    pub fn new() -> Self {
        Self {
            y: 0.0, middle: 0.0, bright: 0.0, pot: 0.0, at: [0.0; 2], ramp_off: 9, home_off: 9, ahead: [[0.0; 2]; DELAY], next: 0, is: [0.0; 2], pen: Pen::default(), seen: 0.0, light: 0,
        }
    }

    pub(crate) fn is_possible(&self) -> bool {
        (self.next as usize) < DELAY
    }

    /// Whether the stick that is asked for is above the voltage of the converter.
    pub fn compares(&self, dac: i8) -> bool {
        self.pot > dac as f32
    }

    pub fn place(&self) -> [f32; 2] {
        self.is
    }

    pub fn is_lit(&self) -> bool {
        self.light > 0
    }

    #[inline]
    pub fn tick(&mut self, pins: Pins, now: u32, trail: &mut Trail) {
        let dac = pins.dac as f32;
        if pins.b & 1 == 0 {
            let which = pins.b >> 1 & 3;
            match which {
                0 => self.y += (dac - self.y) * HOLDS,
                1 => self.middle += (dac - self.middle) * HOLDS,
                2 => self.bright += (dac - self.bright) * HOLDS,
                _ => {}
            }
            self.pot += (pins.pots[which as usize] - self.pot) * POT;
        }
        let runs = if pins.b & 0x80 == 0 {
            self.ramp_off = 0;
            1.0
        } else if (self.ramp_off as usize) < LATE.len() {
            self.ramp_off += 1;
            LATE[self.ramp_off as usize - 1]
        } else {
            0.0
        };
        let home = pins.home || self.home_off < 1;
        self.home_off = if pins.home { 0 } else { (self.home_off + 1).min(9) };
        for (at, (volts, drift)) in self.at.iter_mut().zip([dac, self.y].into_iter().zip(DRIFT)) {
            let mut v = *at + (volts - self.middle) * runs + drift;
            if home {
                v *= HOME;
            }
            *at = v.clamp(-RAIL, RAIL);
        }
        let old = core::mem::replace(&mut self.ahead[self.next as usize], self.at.map(|v| v - self.middle * CYCLES));
        self.next = (self.next + 1) % DELAY as u8;
        let from = self.is;
        self.is = [from[0] + (old[0] - from[0]) * FOLLOWS, from[1] + (old[1] - from[1]) * FOLLOWS];
        if self.bright != self.seen {
            self.seen = self.bright;
            let over = ((self.bright - DARK) / (127.0 - DARK)).clamp(0.0, 1.0);
            self.light = (over * libm::sqrtf(over) * LIGHT) as u16;
        }
        self.draw(if pins.on { self.light } else { 0 }, from, now, trail);
    }

    fn draw(&mut self, light: u16, from: [f32; 2], now: u32, trail: &mut Trail) {
        let pen = &mut self.pen;
        let to = self.is;
        if pen.cycles > 0 {
            let n = pen.cycles as f32 + 1.0;
            let speed = [(to[0] - pen.from[0]) / n, (to[1] - pen.from[1]) / n];
            let goes_on = light == pen.light && pen.cycles < LONGEST && (0..2).all(|i| speed[i] >= pen.least[i] && speed[i] <= pen.most[i]);
            if goes_on {
                (pen.to, pen.cycles) = (to, pen.cycles + 1);
                for (i, speed) in speed.into_iter().enumerate() {
                    pen.least[i] = pen.least[i].max(speed - NEAR / n);
                    pen.most[i] = pen.most[i].min(speed + NEAR / n);
                }
                return;
            }
            self.lift(now, trail);
        }
        if light > 0 {
            let speed = [to[0] - from[0], to[1] - from[1]];
            self.pen = Pen { from, to, light, cycles: 1, least: speed.map(|s| s - NEAR), most: speed.map(|s| s + NEAR) };
        }
    }

    /// Ends the stroke: also at the end of a picture, so that it can be seen.
    pub(crate) fn lift(&mut self, now: u32, trail: &mut Trail) {
        let pen = core::mem::take(&mut self.pen);
        if pen.cycles > 0 {
            let whole = |at: [f32; 2]| at.map(|v| v as i16);
            trail.push(Stroke { from: whole(pen.from), to: whole(pen.to), light: pen.light, cycles: pen.cycles, at: now });
        }
    }
}

impl Default for Beam {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for Trail {
    fn default() -> Self {
        Self::new()
    }
}
