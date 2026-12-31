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
/// Of the way that is still to come: a power of two.
const PLACES: usize = 8;
const FOLLOWS: f32 = 0.34;

/// The grid is dark below this voltage. Above it the light grows faster than the voltage.
const DARK: f32 = 10.0;

/// Where the beam went while it was on, evenly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stroke {
    pub from: [i16; 2],
    pub to: [i16; 2],
    /// In each cycle; [`LIGHT`] is as much as there can be.
    pub light: u16,
    pub cycles: u16,
    /// When it was over.
    pub at: u32,
}

pub const LIGHT: f32 = 16_384.0;
/// More strokes than any game draws in the time that they are remembered.
pub const MOST: usize = 1 << 14;
/// So far may a place be from where the beam was, to make one stroke out of many cycles: a sixth of a line on the TV set.
const NEAR: f32 = 12.0;
const LONGEST: u16 = 2000;

/// Numbers of a stroke, and those in a piece of memory that is looked at whole when something in it was written.
const WORDS: usize = 8;
pub const PAGE: usize = 128;

impl Stroke {
    fn words(&self) -> [u16; WORDS] {
        let (Self { from: [a, b], to: [c, d], light, cycles, at }, half) = (*self, |v: i16| v as u16);
        [half(a), half(b), half(c), half(d), light, cycles, at as u16, (at >> 16) as u16]
    }

    fn of(&[a, b, c, d, light, cycles, low, high]: &[u16; WORDS]) -> Self {
        Self { from: [a as i16, b as i16], to: [c as i16, d as i16], light, cycles, at: low as u32 | (high as u32) << 16 }
    }
}

/// The strokes of the last moment. A new one goes where the oldest one was, so that what stays is at the same place: whoever wants to go back to an
/// earlier moment only needs the pages that were written since.
#[derive(Clone, Debug)]
pub struct Trail {
    words: Vec<u16>,
    touched: Vec<u8>,
    next: u32,
    len: u32,
}

impl Trail {
    fn new() -> Self {
        Self { words: vec![0; MOST * WORDS], touched: vec![1; MOST * WORDS / PAGE], next: 0, len: 0 }
    }

    fn put(&mut self, at: usize, stroke: Stroke) {
        self.touched[at * WORDS / PAGE] = 1;
        self.words[at * WORDS..][..WORDS].copy_from_slice(&stroke.words());
    }

    fn push(&mut self, stroke: Stroke) {
        self.put(self.next as usize % MOST, stroke);
        self.next = (self.next + 1) % MOST as u32;
        self.len = (self.len + 1).min(MOST as u32);
    }

    /// The oldest one is number 0.
    fn get(&self, i: usize) -> Stroke {
        let at = (self.next as usize + MOST - self.len as usize + i) % MOST;
        self.words[at * WORDS..].first_chunk().map_or(Stroke::default(), Stroke::of)
    }

    /// From the oldest one on.
    pub fn iter(&self) -> impl Iterator<Item = Stroke> {
        (0..self.len as usize).map(|i| self.get(i))
    }

    pub(crate) fn forget(&mut self, now: u32, age: u32) {
        while self.len > 0 && now.wrapping_sub(self.get(0).at) > age {
            self.len -= 1;
        }
    }

    /// All its memory, and which pages of it were written since somebody has set that to 0.
    pub fn memory(&mut self) -> (&mut [u16], &mut [u8]) {
        (&mut self.words, &mut self.touched)
    }

    /// Only those that count, from the first place on.
    pub(crate) fn keep(&mut self, k: &mut Keeper) {
        let mut len = self.len;
        len.keep(k);
        if let Keeper::Out(out) = k {
            self.iter().flat_map(|s| s.words()).for_each(|w| out.extend(w.to_le_bytes()));
            return;
        }
        k.refuse_if(len as usize > MOST);
        let len = len.min(MOST as u32);
        for at in 0..len as usize {
            let mut words = [0u16; WORDS];
            words.keep(k);
            self.put(at, Stroke::of(&words));
        }
        (self.next, self.len) = (len % MOST as u32, len);
    }

    /// Only which of them count: the memory is somebody else's business.
    pub(crate) fn keep_places(&mut self, k: &mut Keeper) {
        self.next.keep(k);
        self.len.keep(k);
        k.refuse_if(self.next as usize >= MOST || self.len as usize > MOST);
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
    ahead: [[f32; 2]; PLACES],
    next: u8,
    is: [f32; 2],
    pen: Pen,
    /// What `bright` makes of the beam.
    light: u16,
}
kept!(Beam { y middle bright pot at ramp_off home_off ahead next is pen light });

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
            y: 0.0, middle: 0.0, bright: 0.0, pot: 0.0, at: [0.0; 2], ramp_off: 9, home_off: 9, ahead: [[0.0; 2]; PLACES], next: 0, is: [0.0; 2], pen: Pen::default(), light: 0,
        }
    }

    pub(crate) fn is_possible(&self) -> bool {
        (self.next as usize) < PLACES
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

    /// So many cycles pass with the same at the pins; `now` is the time before them.
    pub fn run(&mut self, pins: Pins, cycles: u32, mut now: u32, trail: &mut Trail) {
        let mut cycles = cycles;
        // The first ones after a change are special: a switch opens late, a capacitor isn't full yet.
        while cycles > 0 {
            let is_open = pins.b & 1 == 0;
            let is_late = pins.b & 0x80 != 0 && (self.ramp_off as usize) < LATE.len() || !pins.home && self.home_off < 1;
            let n = if is_open || is_late { 1 } else { cycles };
            if is_open {
                self.switch(pins);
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
            let home = if pins.home || self.home_off < 1 { HOME } else { 1.0 };
            self.home_off = !pins.home as u8;
            let by = [(pins.dac as f32 - self.middle) * runs + DRIFT[0], (self.y - self.middle) * runs + DRIFT[1]];
            self.go(by, home, if pins.on { self.light } else { 0 }, n, now, trail);
            (cycles, now) = (cycles - n, now.wrapping_add(n));
        }
    }

    /// The converter's voltage goes to one of the capacitors, and one of the sticks to the comparator.
    fn switch(&mut self, pins: Pins) {
        let (dac, which) = (pins.dac as f32, pins.b >> 1 & 3);
        match which {
            0 => self.y += (dac - self.y) * HOLDS,
            1 => self.middle += (dac - self.middle) * HOLDS,
            2 => self.bright += (dac - self.bright) * HOLDS,
            _ => {}
        }
        self.pot += (pins.pots[which as usize] - self.pot) * POT;
        if which == 2 {
            let over = ((self.bright - DARK) / (127.0 - DARK)).clamp(0.0, 1.0);
            self.light = (over * libm::sqrtf(over) * LIGHT) as u16;
        }
    }

    /// The integrators go on by the same in each cycle.
    fn go(&mut self, by: [f32; 2], home: f32, light: u16, cycles: u32, mut now: u32, trail: &mut Trail) {
        let off = self.middle * CYCLES;
        let (mut x, mut y, mut is, mut next) = (self.at[0], self.at[1], self.is, self.next as usize);
        for _ in 0..cycles {
            now = now.wrapping_add(1);
            x = ((x + by[0]) * home).clamp(-RAIL, RAIL);
            y = ((y + by[1]) * home).clamp(-RAIL, RAIL);
            self.ahead[next % PLACES] = [x - off, y - off];
            next = (next + 1) % PLACES;
            let old = self.ahead[(next + PLACES - 1 - DELAY) % PLACES];
            let from = is;
            is = [from[0] + (old[0] - from[0]) * FOLLOWS, from[1] + (old[1] - from[1]) * FOLLOWS];
            if light > 0 || self.pen.cycles > 0 {
                self.draw(light, from, is, now, trail);
            }
        }
        (self.at, self.is, self.next) = ([x, y], is, next as u8);
    }

    fn draw(&mut self, light: u16, from: [f32; 2], to: [f32; 2], now: u32, trail: &mut Trail) {
        let pen = &mut self.pen;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing moves, no switch is on.
    const STILL: Pins = Pins { dac: 0, b: 0x81, home: false, on: false, pots: [0.0; 4] };

    fn run(beam: &mut Beam, pins: Pins, cycles: u32) -> Vec<Stroke> {
        let mut trail = Trail::new();
        beam.run(pins, cycles, 0, &mut trail);
        beam.lift(cycles, &mut trail);
        trail.iter().collect()
    }

    /// With 0 at the sample and hold of the middle and `y` at that of Y. A switch is open for as long as its capacitor needs.
    fn held(y: i8, middle: i8) -> Beam {
        let mut beam = Beam::new();
        run(&mut beam, Pins { dac: middle, b: 0x82, ..STILL }, 20);
        run(&mut beam, Pins { dac: y, b: 0x80, ..STILL }, 20);
        run(&mut beam, Pins { home: true, ..STILL }, 200);
        run(&mut beam, STILL, 20);
        beam
    }

    fn near(is: [f32; 2], wanted: [f32; 2], by: f32) {
        assert!((0..2).all(|i| (is[i] - wanted[i]).abs() < by), "{is:?} is not {wanted:?}");
    }

    /// As far as voltage and time say; the switch lets 1.3 cycles more through when it opens.
    #[test]
    fn it_goes_as_far_as_it_should() {
        let mut beam = held(-60, 0);
        run(&mut beam, Pins { dac: 100, b: 1, ..STILL }, 100);
        run(&mut beam, Pins { dac: 100, ..STILL }, 40);
        near(beam.place(), [100.0 * 101.3, -60.0 * 101.3], 15.0);
    }

    /// It lags behind: nothing moves until the coils do, and it needs some time to stand.
    #[test]
    fn it_comes_late() {
        let mut beam = held(0, 0);
        let before = beam.place();
        let ramp = Pins { dac: 100, b: 1, ..STILL };
        run(&mut beam, ramp, DELAY as u32);
        near(beam.place(), before, 1.0);
        run(&mut beam, ramp, 1);
        near(beam.place(), [before[0] + 100.0 * FOLLOWS, before[1]], 1.0);
    }

    /// The middle's voltage counts against both ways, and shifts the picture itself.
    #[test]
    fn the_middle_is_taken_off() {
        let mut beam = held(50, 20);
        near(beam.place(), [-20.0 * CYCLES; 2], 25.0);
        run(&mut beam, Pins { dac: 20, b: 1, ..STILL }, 100);
        run(&mut beam, Pins { dac: 20, ..STILL }, 40);
        near(beam.place(), [-20.0 * CYCLES, 30.0 * 101.3 - 20.0 * CYCLES], 25.0);
    }

    /// A picture's time without going home is about a millimetre of 240.
    #[test]
    fn it_drifts_a_little() {
        let mut beam = held(0, 0);
        let before = beam.place();
        run(&mut beam, STILL, 10_000);
        let by = [0, 1].map(|i| beam.place()[i] - before[i]);
        assert!(by[0] > 100.0 && by[0] < 600.0 && by[1] < -50.0 && by[1] > -600.0, "{by:?}");
        // And home it is where it was.
        run(&mut beam, Pins { home: true, ..STILL }, 100);
        near(beam.place(), [0.0; 2], 5.0);
    }

    /// Dark below its limit, and more than twice as bright with twice the voltage above it.
    #[test]
    fn light() {
        let of = |z: i8| {
            let mut beam = held(0, 0);
            run(&mut beam, Pins { dac: z, b: 0x84, ..STILL }, 30);
            run(&mut beam, Pins { on: true, ..STILL }, 50)
        };
        assert!(of(5).is_empty() && of(-100).is_empty());
        let [half, whole] = [of(68), of(126)].map(|s| {
            assert_eq!((s.len(), s[0].cycles), (1, 50));
            s[0].light as f32 / LIGHT
        });
        assert!(whole > 0.95 && whole <= 1.0 && half < 0.45 && half > 0.25, "{half} {whole}");
    }

    /// One stroke as long as it goes straight on, however many cycles, and where it turns two.
    #[test]
    fn strokes() {
        let mut beam = held(0, 0);
        run(&mut beam, Pins { dac: 100, b: 0x84, ..STILL }, 30);
        let mut trail = Trail::new();
        beam.run(Pins { dac: 80, b: 1, on: true, ..STILL }, 200, 0, &mut trail);
        beam.run(Pins { dac: -80, b: 1, on: true, ..STILL }, 200, 200, &mut trail);
        beam.lift(400, &mut trail);
        let all: Vec<Stroke> = trail.iter().collect();
        // The corner is a curve of some short ones.
        assert!((2..16).contains(&all.len()), "{all:?}");
        assert_eq!(all.iter().map(|s| s.cycles as u32).sum::<u32>(), 400);
        assert!(all.windows(2).all(|two| two[0].to == two[1].from), "{all:?}");
        assert!(all.iter().filter(|s| s.cycles > 100).count() == 2);
    }
}
