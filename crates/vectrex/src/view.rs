//! A picture for a TV set out of strokes of light.
//!
//! The beam of the TV set draws lines from left to right and can't follow a vector, so each stroke is laid over the points that it would light: as
//! wide as a beam is, as bright as it was slow, and with round ends. That is calculated, not sampled: a stroke is a point of light that is
//! moved along a line, and how much of that falls on a place has a formula. So a dot, a slow line and a fast one all come out of the same.
//! All of it is light, which adds up; only the last step makes numbers for a screen of it.
//!
//! # What is seen of which picture
//!
//! A game draws 50 pictures a second or fewer, and never with the pace of the TV set. Whoever showed what was drawn since the last picture would see some
//! lines twice and others not at all: it flickers and jumps. A glass that glows and an eye that is slow make one picture of it. Here a stroke stays until the
//! beam comes by there again, which is as long after the next beginning of the game's picture as this one was after its own ([`Shown`]). It goes as
//! the new one comes, so that what doesn't move is as bright all the time. What is left of it glows on for a moment.

use alloc::{vec, vec::Vec};

use crate::beam::{LIGHT, Stroke, TALL};
use crate::{CLOCK, REMEMBERED, SEES, Vectrex};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    Upright,
    /// Its top is at the left, or at the right.
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub width: usize,
    pub height: usize,
    /// How many points beside each other are as long as one line is high.
    pub aspect: f32,
    pub turn: Turn,
    /// Lines on which the glass of the tube is, from top to bottom: the rest is behind the edge of the TV set.
    pub lines: f32,
    /// Half of the width of the beam, in lines, to where nothing is left of it.
    pub beam: f32,
    /// How much of the light is scattered in the glass.
    pub glow: f32,
    /// How much still glows when the beam has gone on, and cycles until that is a third.
    pub after: (f32, f32),
}

/// How the light becomes numbers: red, green and blue of the foil in front of the glass, up to 1.
pub struct Tones(Vec<u32>);

/// Where the light of a fast line at full voltage comes to.
const EXPOSURE: f32 = 0.5;
/// A light is looked up by the upper bits of its number, its size and the first 6 binary places: 1.6 percent from one to the next, everywhere.
const PLACES: u32 = 23 - 6;
/// Below this it is dark, and above the other nothing gets brighter.
const DIMMEST: f32 = 1.0 / 16_384.0;
const BRIGHTEST: f32 = 15.9;
const FIRST: u32 = DIMMEST.to_bits() >> PLACES;
const TONES: usize = 18 * 64;

impl Tones {
    pub fn new(foil: [f32; 3]) -> Self {
        let tone = |i: usize| {
            if i == 0 {
                return 0;
            }
            let light = 1.0 - libm::expf(-f32::from_bits((FIRST + i as u32) << PLACES));
            foil.iter().fold(0, |all, part| all << 8 | (libm::powf(light * part, 1.0 / 2.2) * 255.0 + 0.5) as u32)
        };
        Self((0..TONES).map(tone).collect())
    }

    #[inline(always)]
    fn of(&self, light: f32) -> u32 {
        self.0[((light.clamp(DIMMEST, BRIGHTEST).to_bits() >> PLACES) - FIRST) as usize % TONES]
    }
}

/// When a stroke is seen, and how much of it.
struct Shown<'a> {
    now: u32,
    begins: &'a [u32],
    after: (f32, f32),
    /// So that what stands still is as bright with much of that as without.
    gain: f32,
}

/// The new one comes and the old one goes in so many cycles: a line that is drawn a bit earlier or later each time neither blinks nor is there twice.
const CHANGE: f32 = 4_500.0;
/// A game that takes longer than this for a picture is seen to blink, as on the real one.
const PATIENCE: u32 = 105_000;
/// Without a timer that says when a picture begins: 30 ms.
const WINDOW: u32 = 45_000;
/// Less than this isn't seen.
const LEAST: f32 = 0.012;

impl Shown<'_> {
    /// Cycles from the time of a stroke to when the beam comes by there again.
    fn stays(&self, at: u32) -> u32 {
        let age = self.now.wrapping_sub(at);
        // The beginning of its picture, as the place in the list; each one before it is one of a later picture.
        let Some(own) = self.begins.iter().position(|b| self.now.wrapping_sub(*b) >= age) else {
            // Before all that is known. If the first beginning is long ago, the timer isn't used.
            return self.begins.last().map_or(WINDOW, |b| age - self.now.wrapping_sub(*b)).min(WINDOW);
        };
        let offset = self.now.wrapping_sub(self.begins[own]) - age;
        if own == 0 && offset > PATIENCE {
            return WINDOW;
        }
        // It comes in the next picture, or not at all if that is over before; then it goes with the end of it.
        let Some(next) = own.checked_sub(1) else { return PATIENCE };
        let back = self.begins[next].wrapping_sub(at) + offset;
        let end = next.checked_sub(1).map_or(u32::MAX, |after| self.begins[after].wrapping_sub(at));
        back.min(end).min(PATIENCE)
    }

    fn part(&self, at: u32) -> f32 {
        let smooth = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let age = self.now.wrapping_sub(at);
        let gone = age as f32 - self.stays(at) as f32;
        let (come, goes) = (smooth(age as f32 / CHANGE), smooth(gone / CHANGE));
        let glows = if gone > 0.0 { self.after.0 * libm::expf(-gone / self.after.1) } else { self.after.0 };
        self.gain * (come * (1.0 - goes) + goes * glows)
    }
}

/// A stroke on the picture, in lines from its middle.
struct Line {
    from: [f32; 2],
    /// Its direction, 1 long.
    to: [f32; 2],
    len: f32,
    light: f32,
    /// The lines of the picture that it touches.
    rows: [f32; 2],
}

/// The glow is calculated on fields of so many lines.
const FIELD: f32 = 8.0;
/// Lines of the picture that are made in one go.
pub const ROWS: usize = 32;

/// All that a picture needs before its lines can be made, each for itself.
pub struct Plan<'a> {
    view: View,
    tones: &'a Tones,
    lines: Vec<Line>,
    glow: Vec<f32>,
    fields: [usize; 2],
}

impl View {
    /// Where a place of the beam is in the picture, in lines from its middle: to the right and down.
    fn place(&self, [x, y]: [i16; 2]) -> [f32; 2] {
        let scale = self.lines / (2.0 * TALL);
        let (x, y) = (x as f32 * scale, y as f32 * scale);
        match self.turn {
            Turn::Upright => [x, -y],
            Turn::Left => [-y, -x],
            Turn::Right => [y, x],
        }
    }

    /// `pen`: where a light pen is, which is to be seen, too.
    pub fn plan<'a>(&self, machine: &Vectrex, tones: &'a Tones, pen: Option<[f32; 2]>) -> Plan<'a> {
        // Turned, it is as wide as the TV set is, and as high as the glass was wide.
        let view = *self;
        let scale = view.lines / (2.0 * TALL);
        let (strength, time) = view.after;
        let period = 30_000.0;
        let gain = 1.0 / (1.0 + strength / (libm::expf(period / time) - 1.0));
        let shown = Shown { now: machine.board.now(), begins: machine.board.begins(), after: view.after, gain };
        let half = [view.width as f32 / view.aspect / 2.0, view.height as f32 / 2.0];
        let fields = [(2.0 * half[0] / FIELD) as usize + 3, (2.0 * half[1] / FIELD) as usize + 3];
        let mut glow = vec![0.0; fields[0] * fields[1]];
        // As bright in 288 lines as in 576: the light of a point falls on fewer of them.
        let exposure = EXPOSURE * 576.0 * scale * 576.0 / view.lines / LIGHT * 1.6;
        let mut lines = Vec::with_capacity(1024);
        // A cross around the place, open in its middle.
        let marks = pen.into_iter().flat_map(|at| {
            [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]].map(|way: [f32; 2]| {
                let end = |far: f32| [0, 1].map(|i| (at[i] + way[i] * far * SEES) as i16);
                (Stroke { from: end(0.6), to: end(1.4), light: (LIGHT * 0.6) as u16, cycles: 12, at: 0 }, 1.0)
            })
        });
        for (s, part) in machine.trail().iter().map(|s| (s, shown.part(s.at))).chain(marks) {
            if part < LEAST {
                continue;
            }
            let (from, to) = (view.place(s.from), view.place(s.to));
            let way = [to[0] - from[0], to[1] - from[1]];
            let len = libm::sqrtf(way[0] * way[0] + way[1] * way[1]).max(0.05);
            let light = s.light as f32 * s.cycles as f32 * part * exposure;
            if view.glow > 0.0 {
                let steps = (len / FIELD) as usize + 1;
                for i in 0..steps {
                    let at = (i as f32 + 0.5) / steps as f32;
                    let [x, y] = [0, 1].map(|n| (from[n] + way[n] * at + half[n]) / FIELD + 0.5);
                    // Outside of the picture there is still glass.
                    if x < 0.0 || y < 0.0 || x >= (fields[0] - 1) as f32 || y >= (fields[1] - 1) as f32 {
                        continue;
                    }
                    let (column, row) = (x as usize, y as usize);
                    let (right, down) = (x - column as f32, y - row as f32);
                    let light = light / steps as f32;
                    let cell = row * fields[0] + column;
                    glow[cell] += light * (1.0 - right) * (1.0 - down);
                    glow[cell + 1] += light * right * (1.0 - down);
                    glow[cell + fields[0]] += light * (1.0 - right) * down;
                    glow[cell + fields[0] + 1] += light * right * down;
                }
            }
            let to_1 = if len > 0.06 { [way[0] / len, way[1] / len] } else { [1.0, 0.0] };
            let rows = [from[1].min(to[1]) - view.beam + half[1], from[1].max(to[1]) + view.beam + half[1]];
            if rows[1] < 0.0 || rows[0] > view.height as f32 {
                continue;
            }
            lines.push(Line { from, to: to_1, len, light: light / len, rows });
        }
        if view.glow > 0.0 {
            // Again and again the mean of three fields is nearly a bell.
            let by = view.glow / (FIELD * FIELD);
            for _ in 0..5 {
                blur(&mut glow, fields);
            }
            glow.iter_mut().for_each(|g| *g *= by);
        }
        Plan { view, tones, lines, glow, fields }
    }
}

/// The mean of each field and its neighbours, in both directions. Beyond the edge it is dark.
fn blur(glow: &mut [f32], [width, _]: [usize; 2]) {
    for row in glow.chunks_exact_mut(width) {
        let mut before = 0.0;
        for i in 0..width {
            let now = row[i];
            row[i] = (before + now + row.get(i + 1).copied().unwrap_or(0.0)) * (1.0 / 3.0);
            before = now;
        }
    }
    let mut above = vec![0.0; width];
    let rows = glow.len() / width;
    for y in 0..rows {
        for (x, above) in above.iter_mut().enumerate() {
            let now = glow[y * width + x];
            let below = glow.get((y + 1) * width + x).copied().unwrap_or(0.0);
            glow[y * width + x] = (*above + now + below) * (1.0 / 3.0);
            *above = now;
        }
    }
}

impl Plan<'_> {
    /// Writes `out`, which is whole lines of the picture from the line `top` on, at most [`ROWS`] of them.
    pub fn draw(&self, top: usize, out: &mut [u32], light: &mut Vec<f32>) {
        let width = self.view.width;
        light.clear();
        light.resize(out.len(), 0.0);
        let rows = (out.len() / width).min(ROWS);
        let mut touched = [[usize::MAX, 0]; ROWS];
        let half = [width as f32 / 2.0, self.view.height as f32 / 2.0];
        let (beam, narrow) = (self.view.beam, 1.0 / self.view.aspect);
        for line in &self.lines {
            if line.rows[1] < top as f32 || line.rows[0] > (top + rows) as f32 {
                continue;
            }
            let first = ((line.rows[0] - 0.5) as usize).max(top);
            let last = ((line.rows[1] + 0.5) as usize).min(top + rows);
            for y in first..last {
                let down = y as f32 + 0.5 - half[1] - line.from[1];
                // Between which places of this row it is near enough: beside the stroke, and not beyond its ends.
                let (mut left, mut right) = (f32::MIN, f32::MAX);
                let mut within = |by: f32, from: f32, least: f32, most: f32| {
                    // least <= from + by * x <= most
                    if by.abs() > 1e-4 {
                        let (a, b) = ((least - from) / by, (most - from) / by);
                        (left, right) = (left.max(a.min(b)), right.min(a.max(b)));
                    } else if from < least || from > most {
                        right = f32::MIN;
                    }
                };
                within(line.to[0], down * line.to[1], -beam, line.len + beam);
                within(-line.to[1], down * line.to[0], -beam, beam);
                if left >= right {
                    continue;
                }
                let place = |x: f32| (x + line.from[0]) * self.view.aspect + half[0];
                let (a, b) = (place(left).max(0.0) as usize, (place(right).max(0.0) as usize + 1).min(width));
                if a >= b {
                    continue;
                }
                let seen = &mut touched[y - top];
                *seen = [seen[0].min(a), seen[1].max(b)];
                let row = &mut light[(y - top) * width + a..(y - top) * width + b];
                let x = (a as f32 + 0.5 - half[0]) * narrow - line.from[0];
                let along = x * line.to[0] + down * line.to[1];
                let beside = down * line.to[0] - x * line.to[1];
                lay(row, [along, beside], [line.to[0] * narrow, -line.to[1] * narrow], line.len, 1.0 / beam, line.light);
            }
        }
        for (i, out) in out.chunks_exact_mut(width).take(rows).enumerate() {
            let light = &light[i * width..][..width];
            self.finish(top + i, light, touched[i], out);
        }
    }

    /// Numbers for a row, of which only the columns in `touched` have light of their own.
    fn finish(&self, y: usize, light: &[f32], touched: [usize; 2], out: &mut [u32]) {
        // The middle of field n is at n lines times its size, half a field before the picture for the first one.
        let row = (y as f32 + 0.5) / FIELD + 0.5;
        let (above, down) = (row as usize, row - row as usize as f32);
        let step = 1.0 / (self.view.aspect * FIELD);
        let of = |column: usize| {
            let at = above * self.fields[0] + column;
            self.glow[at] * (1.0 - down) + self.glow[at + self.fields[0]] * down
        };
        let (mut x, mut column) = (0, 0);
        let mut b = of(0);
        while x < out.len() {
            let a = core::mem::replace(&mut b, of(column + 1));
            // The points between the middles of two fields.
            let end = (((column as f32 + 0.5) / step + 0.5) as usize).clamp(x, out.len());
            let (light, out) = (&light[x..end], &mut out[x..end]);
            if a + b < DIMMEST && (end <= touched[0] || x >= touched[1]) {
                out.fill(0);
            } else {
                let by = (b - a) * step;
                let mut glow = a + by * (x as f32 + 0.5 - (column as f32 - 0.5) / step);
                for (light, out) in light.iter().zip(out) {
                    *out = self.tones.of(light + glow);
                    glow += by;
                }
            }
            (x, column) = (end, column + 1);
        }
    }
}

/// The light of one stroke on points of a row. `at`: where the first one is, along the stroke and beside it; `by`: how that changes from point to point.
///
/// Across the stroke the beam is (1 - q²)³, which is nearly a bell and has an end. Along it, it is what lies between two of its integrals.
#[inline(always)]
fn lay(row: &mut [f32], at: [f32; 2], by: [f32; 2], len: f32, narrow: f32, light: f32) {
    // 35/32: then all of it is 1.
    const ALL: f32 = 35.0 / 32.0;
    let up_to = |x: f32| {
        let q = x.clamp(-1.0, 1.0);
        let s = q * q;
        q * (1.0 - s * (1.0 - s * (0.6 - s * (1.0 / 7.0))))
    };
    let (along, beside) = (at[0] * narrow, at[1] * narrow);
    let (by, across) = (by[0] * narrow, by[1] * narrow);
    let len = len * narrow;
    let light = light * narrow * ALL * ALL;
    let one = |i: f32| {
        let q = beside + across * i;
        let near = (1.0 - q * q).max(0.0);
        let a = along + by * i;
        light * near * near * near * (up_to(a) - up_to(a - len))
    };
    const EACH: [f32; 8] = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
    let (chunks, rest) = row.as_chunks_mut::<8>();
    let mut i = 0.0;
    for chunk in chunks {
        for (to, n) in chunk.iter_mut().zip(EACH) {
            *to += one(i + n);
        }
        i += 8.0;
    }
    for (to, n) in rest.iter_mut().zip(EACH) {
        *to += one(i + n);
    }
}

const _: () = assert!(REMEMBERED > PATIENCE && CLOCK == 1_500_000);
