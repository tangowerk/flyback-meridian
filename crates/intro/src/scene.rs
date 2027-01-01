//! The picture, line by line: a moon over mountains and a floor that mirrors it, the name, what is new, and a scroller.
//!
//! Drawn in large pixels, about 320x240 to 384x288 on every screen. Moves in whole pixels, as anything else
//! judders, and nothing bright stays in its place: the screen may stay for long, and tubes burn in.

use crate::{BARS, Bar, VOICES, sine};

/// 8x8 pixels per character from the space to the tilde, the left pixel in the lowest bit. Public domain:
/// github.com/dhepper/font8x8.
static FONT: &[u8; 95 * 8] = include_bytes!("font8x8.bin");

/// Five dots and a gap, the letters that the shell has on most screens (crates/term).
const SMALL: usize = 6;
static SMALL_FONT: [[u8; 8]; 95] = small_font(include_bytes!("../../term/src/narrow.txt"));

/// Groups of a line with sixteen letters and eight with their dots side by side.
const fn small_font(text: &[u8]) -> [[u8; 8]; 95] {
    let (mut letters, mut at, mut first) = ([[0; 8]; 95], 0, 0);
    while first < 95 {
        // The last of these groups ends with a sign that isn't ASCII.
        while text[at] != b'\n' {
            at += 1;
        }
        at += 1;
        let mut row = 0;
        while row < 8 {
            let mut x = 0;
            while text[at] != b'\n' {
                if text[at] == b'#' && first + x / SMALL < 95 {
                    letters[first + x / SMALL][row] |= 1 << (x % SMALL);
                }
                (at, x) = (at + 1, x + 1);
            }
            (at, row) = (at + 1, row + 1);
        }
        first += 16;
    }
    letters
}

/// The tube from the side, and its three rays, the left dot in the highest bit.
#[rustfmt::skip]
static TUBE: [[u32; 22]; 2] = [[
    0b00000000000000000000001111100000,
    0b00000000000000000011111111110000,
    0b00000000000000001111110000111000,
    0b00000000000000011100000000011000,
    0b00000000000001111000000000011000,
    0b00000000000011100000000000001100,
    0b00000000001111000000000000001100,
    0b11111111111100000000000000001100,
    0b11111111111000000000000000001100,
    0b11000000000000000000000000001100,
    0b11000000000000000000000000001100,
    0b11000000000000000000000000001100,
    0b11000000000000000000000000001100,
    0b11111111110000000000000000001100,
    0b11111111111100000000000000001100,
    0b00000000001111000000000000001100,
    0b00000000000011100000000000001100,
    0b00000000000001111000000000011000,
    0b00000000000000011100000000011000,
    0b00000000000000001111110000111000,
    0b00000000000000000011111111110000,
    0b00000000000000000000001111100000,
], [
    0b00000000000000000000000000000000,
    0b00000000000000000000000000000000,
    0b00000000000000000000000000000000,
    0b00000000000000000000000000000000,
    0b00000000000000000000000000000000,
    0b00000000000000000000001100000000,
    0b00000000000000000000111000000000,
    0b00000000000000000011100000000000,
    0b00000000000000001110000000000000,
    0b00000000000001111000000000000000,
    0b00001111111111111111111111000000,
    0b00001111111111111111111111000000,
    0b00000000000001111000000000000000,
    0b00000000000000001110000000000000,
    0b00000000000000000011100000000000,
    0b00000000000000000000111000000000,
    0b00000000000000000000001100000000,
    0b00000000000000000000000000000000,
    0b00000000000000000000000000000000,
    0b00000000000000000000000000000000,
    0b00000000000000000000000000000000,
    0b00000000000000000000000000000000,
]];
/// Dots of it.
const MARK: (i32, i32) = (31, 22);

/// 5x7 each, the left pixel in the highest bit; the I has 3.
static FLYBACK: [[u8; 7]; 7] = [
    [0b11111, 0b11111, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
    [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111, 0b11111],
    [0b10001, 0b10001, 0b11011, 0b01110, 0b00100, 0b00100, 0b00100],
    [0b11110, 0b10011, 0b10011, 0b11110, 0b10011, 0b11111, 0b11110],
    [0b01110, 0b11111, 0b10001, 0b10001, 0b11111, 0b11111, 0b10001],
    [0b01111, 0b11111, 0b10000, 0b10000, 0b10000, 0b11111, 0b01111],
    [0b10001, 0b10011, 0b10110, 0b11100, 0b10110, 0b10011, 0b10001],
];
static MERIDIAN: [[u8; 7]; 8] = [
    [0b10001, 0b11011, 0b11111, 0b11111, 0b10101, 0b10001, 0b10001],
    [0b11111, 0b11111, 0b10000, 0b11110, 0b10000, 0b11111, 0b11111],
    [0b11110, 0b11111, 0b10001, 0b11110, 0b10110, 0b10011, 0b10001],
    [0b111, 0b111, 0b010, 0b010, 0b010, 0b111, 0b111],
    [0b11110, 0b11111, 0b10001, 0b10001, 0b10001, 0b11111, 0b11110],
    [0b111, 0b111, 0b010, 0b010, 0b010, 0b111, 0b111],
    [0b01110, 0b11111, 0b10001, 0b10001, 0b11111, 0b11111, 0b10001],
    [0b10001, 0b11001, 0b11101, 0b11111, 0b10111, 0b10011, 0b10001],
];
/// Between two letters, in dots: the small ones stand wide apart.
const GAPS: [i32; 2] = [3, 1];

const fn letter_width(letter: &[u8; 7]) -> i32 {
    if letter[2] == 0b010 { 3 } else { 5 }
}

/// The large word, in dots.
const LARGE_WIDTH: i32 = {
    let (mut i, mut wide) = (0, -GAPS[1]);
    while i < MERIDIAN.len() {
        wide += letter_width(&MERIDIAN[i]) + GAPS[1];
        i += 1;
    }
    wide
};

/// Large pixels in a dot of the small word and of the large one, and the size of both words with the tube.
fn logo_size(width: i32) -> (i32, i32, i32, i32) {
    let all = |large: i32| {
        let small = (large + 1) / 2;
        (small, large, (MARK.0 + 5) * small + LARGE_WIDTH * large, MARK.1 * small)
    };
    (1..5).rev().map(all).find(|a| a.2 <= width * 7 / 8).unwrap_or(all(1))
}

const SCROLLER: &[u8] = concat!(
    "HELLO!   THIS IS FLYBACK MERIDIAN, AN OPERATING SYSTEM FOR THE TUBE.   ONE USER, ONE APP, EVERY CYCLE.   PRESS ANY KEY AND TELL IT WHAT TO DO",
    "   ***   YOU MAY HAVE KNOWN IT AS LUNEO BEAM   ***   NO LINUX INSIDE: BARE METAL RUST ON A RASPBERRY PI   ***   PICTURE: EVERY LINE DRAWN FRESH FOR ",
    "EVERY FRAME   ***   MUSIC: ",
    env!("MUSIC_CREDIT"),
    "   ***   GREETINGS TO EVERYONE WHO STILL OWNS A REAL TUBE   ***   STAY A WHILE, THE MOON IS NICE TONIGHT ...            ",
)
.as_bytes();

/// What is new: `=` begins a heading, `*` a point. A point longer than `COLUMNS` less the two for its arrow gets a second row; on narrow screens more do.
static CHANGES: &str = include_str!("changes.txt");
const COLUMNS: usize = 48;
/// Lines from row to row, and the part of the picture where they scroll.
const PITCH: i32 = 10;
const BOX: core::ops::Range<i32> = 82..154;
/// So many rows can be seen at once, the first and the last in part.
const ROWS: usize = (BOX.end - BOX.start) as usize / PITCH as usize + 2;

/// A heading, a point, or how one goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Heading(&'static str),
    Point(&'static str),
    More(&'static str),
}

/// What is new in rows of so many letters.
fn rows(columns: usize) -> impl Iterator<Item = Row> {
    CHANGES.lines().flat_map(move |line| {
        let (kind, words) = line.split_at(1);
        let (mut left, mut is_first) = (Some(words), true);
        core::iter::from_fn(move || {
            let all = left?;
            if kind == "=" {
                left = None;
                return Some(Row::Heading(all));
            }
            // At the last space that still fits, or in the middle of a word that is longer than a row.
            let (row, rest) = match all.len() {
                n if n <= columns => (all, None),
                _ => match all.as_bytes()[..=columns].iter().rposition(|b| *b == b' ') {
                    Some(at) => (&all[..at], Some(&all[at + 1..])),
                    None => (&all[..columns], Some(&all[columns..])),
                },
            };
            left = rest;
            Some(if core::mem::take(&mut is_first) { Row::Point(row) } else { Row::More(row) })
        })
    })
}

const POINT: u32 = 0x50_C8FF;
const TEXT: u32 = 0xE8_E8FF;
const HEADING: u32 = 0xFF_E040;

/// Where the sky ends.
const HORIZON: i32 = 184;
const STARS: usize = 90;
/// How far away they begin.
const FAR: u32 = 256;
/// The widest screen in large pixels: below twice 320.
const MAX_WIDTH: usize = 640;

/// A star, with the way it came if it is fast.
#[derive(Clone, Copy, Default)]
struct Star {
    from: (i32, i32),
    to: (i32, i32),
    color: u32,
}

/// What the music does now.
#[derive(Clone, Copy, Default)]
pub struct Sound {
    /// How loud its voices are.
    pub levels: [u8; VOICES],
    pub bars: [Bar; BARS],
}

/// One frame.
pub struct Scene {
    frame: u32,
    /// Frames since the screen came, for the opening.
    age: i32,
    /// The same without an end.
    since: u32,
    levels: [u8; VOICES],
    bars: [Bar; BARS],
    /// Large pixels: size in real ones, and how many.
    scale: (usize, usize),
    width: i32,
    /// Lines that taller screens have more, above everything.
    top: i32,
    stars: [Star; STARS],
    columns: [Column; MAX_WIDTH],
    /// What is new: letters in a row with the arrow, the rows that can be seen now, and how far the first one is above the box.
    letters: usize,
    rows: [Option<Row>; ROWS],
    above: i32,
    /// The line of large pixels that was drawn last.
    drawn: Option<usize>,
    large: [u32; MAX_WIDTH],
}

/// What is the same in all lines of a frame: every line would take its sines and divisions anew.
#[derive(Clone, Copy, Default)]
struct Column {
    /// The lower edge of the aurora, and how bright it is.
    edge: i16,
    folds: i16,
    mountain: i16,
    /// Where the scroller swings to.
    swing: i16,
}

/// A way that begins fast and comes to rest after 64 frames, `FAR` long: a star is where it was then.
fn rush(t: u32) -> u32 {
    if t < 64 { t * 8 - t * t / 16 } else { FAR }
}

/// Knuth's multiplicative hash: scattered, the same in every frame.
fn hash(i: u32) -> u32 {
    i.wrapping_add(1).wrapping_mul(2_654_435_761)
}

impl Scene {
    /// `since`: frames since the screen came.
    pub fn new((width, height): (usize, usize), frame: u32, since: u32, Sound { levels, bars }: Sound) -> Self {
        // Console modes have wide pixels, 720x240 narrow ones: about the same size on every screen.
        let scale = ((width / 320).max(1), (height / 240).max(1));
        let (width, height) = ((width / scale.0).min(MAX_WIDTH) as i32, (height / scale.1) as i32);
        // Room for multiples; the jump every 51 days at 60 Hz doesn't matter.
        let frame = frame % (1 << 28);
        let age = since.min(1 << 16) as i32;
        let mut scene = Self { frame, age, since, levels, bars, scale, width, top: (height - 240) / 2, stars: [Star::default(); STARS], columns: [Column::default(); MAX_WIDTH], letters: letters(width), rows: [None; ROWS], above: 0, drawn: None, large: [0; MAX_WIDTH] };
        for i in 0..STARS {
            scene.stars[i] = scene.star(i as u32);
        }
        for x in 0..scene.width as u32 {
            scene.columns[x as usize] = scene.column(x);
        }
        scene.find_rows();
        scene
    }

    /// Draws the lines from `first` on, as many as `lines` yields.
    pub fn draw<'l>(&mut self, first: usize, lines: impl Iterator<Item = &'l mut [u32]>) {
        for (i, line) in lines.enumerate() {
            let y = (first + i) / self.scale.1;
            // The one before is the same in most cases, also for whoever wants one line at a time.
            if self.drawn != Some(y) {
                let mut large = [0; MAX_WIDTH];
                self.line(y as i32, &mut large[..self.width as usize]);
                (self.drawn, self.large) = (Some(y), large);
            }
            let (whole, rest) = line.split_at_mut((self.width as usize * self.scale.0).min(line.len()));
            for (to, &color) in whole.chunks_mut(self.scale.0).zip(&self.large) {
                to.fill(color);
            }
            rest.fill(0);
        }
    }

    fn line(&self, y: i32, line: &mut [u32]) {
        line.fill(0);
        let y = y - self.top;
        let horizon = self.horizon();
        if y < horizon {
            self.sky(y, line);
            self.changes(y, line);
        } else {
            self.ground(y - horizon, line);
        }
        self.scroller(y, line);
    }

    fn horizon(&self) -> i32 {
        HORIZON + sine(self.frame / 37, 2)
    }

    /// All that the floor mirrors.
    fn sky(&self, y: i32, line: &mut [u32]) {
        line.fill(mix(0, 0x30_0C48, (y - 90).clamp(0, 95), 95));
        self.aurora(y, line);
        for star in &self.stars {
            star.draw(y, line);
        }
        self.shooting_star().draw(y, line);
        self.moon(y, line);
        self.mountains(y, line);
        self.bars(y, line);
        self.logo(y, line);
    }

    /// They come out of the middle; at the beginning, and now and then, in a rush.
    fn star(&self, i: u32) -> Star {
        let hash = hash(i);
        // A rush goes once around, so nothing jumps at its end.
        let burst = self.frame % 1300;
        let way = |frame: u32, burst: u32, since: u32| frame / 2 + rush(burst) + rush(since);
        let now = way(self.frame, burst, self.since.min(64));
        let before = way(self.frame.saturating_sub(3), burst.saturating_sub(3), self.since.min(64).saturating_sub(3));
        let speed = now.saturating_sub(before).min(40);
        let near = (hash >> 7).wrapping_add(now) % FAR;
        let (x, y) = ((hash >> 20) as i32 - 2048, (hash >> 8 & 0xFFF) as i32 - 2048);
        let at = |z: i32| (self.width / 2 + x * 20 / z, 76 + y * 14 / z);
        let z = (FAR - near) as i32 + 12;
        let bright = mix(0x18_1830, 0xE0_E0FF, near as i32, FAR as i32);
        Star { from: at(z + speed as i32), to: at(z), color: bright }
    }

    fn column(&self, x: u32) -> Column {
        let peak = |i: u32| 3 + (hash(i.wrapping_mul(2)) >> 20) as i32 % 40;
        let at = x + self.frame / 24;
        let mountain = (peak(at / 20) * (20 - at % 20) as i32 + peak(at / 20 + 1) * (at % 20) as i32) / 20 * self.age.min(50) / 50;
        let edge = HORIZON - 26 + sine(x + self.frame / 5, 13) + sine((x * 2).wrapping_sub(self.frame / 7), 6);
        let folds = 150 + sine(x * 3 + self.frame / 4, 55) + sine((x * 7).wrapping_sub(self.frame / 3), 40);
        Column { edge: edge as i16, folds: folds as i16, mountain: mountain as i16, swing: sine(x + self.frame * 3, 6) as i16 }
    }

    /// Far away; the music's bars are in front of them.
    fn mountains(&self, y: i32, line: &mut [u32]) {
        let above = self.horizon() - y;
        if above > 44 {
            return;
        }
        let (fill, edge) = (0x1A_0A38, 0x70_38B8);
        let last = self.column(self.width as u32);
        let mut before = self.columns[0].mountain as i32;
        for (p, next) in line.iter_mut().zip(self.columns[1..self.width as usize].iter().chain([&last])) {
            let next = next.mountain as i32;
            if above <= before {
                let steep = (next - before).abs().max(1);
                *p = if above > before - steep { edge } else { mix(fill, edge, (above * 2 - before).max(0), before.max(1) * 5) };
            }
            before = next;
        }
    }

    /// The music from the low to the high notes, in rows of lamps in front of the mountains. The floor mirrors them.
    fn bars(&self, y: i32, line: &mut [u32]) {
        const HIGH: i32 = 27;
        let above = self.horizon() - 1 - y;
        // One line in three is dark, but none of those that the floor shows.
        if !(0..HIGH).contains(&above) || above % 3 == 2 {
            return;
        }
        let lamp = above / 3;
        let color = mix(0xD0_2090, 0xFF_E040, lamp, HIGH / 3 - 1);
        let lamps = |level: u8| (level as i32 * (HIGH / 3) + 254) / 255;
        for (i, bar) in self.bars.iter().enumerate() {
            let edge = |i: usize| i as i32 * self.width / BARS as i32;
            let color = match () {
                _ if lamp < lamps(bar.now) => color,
                _ if lamp + 1 == lamps(bar.peak) => mix(color, 0xFF_FFFF, 1, 2),
                _ => continue,
            };
            for x in edge(i) + 1..edge(i + 1) - 1 {
                put(line, x, color);
            }
        }
    }

    /// Faint curtains of light over the mountains, that move slowly: nothing there takes the eyes off the text.
    fn aurora(&self, y: i32, line: &mut [u32]) {
        const HEIGHT: i32 = 74;
        /// From its lower edge up.
        const COLORS: [u32; HEIGHT as usize] = {
            let mut colors = [0; HEIGHT as usize];
            let mut up = 0;
            while up < HEIGHT {
                colors[up as usize] = mix(0x10_8070, 0x50_2090, up, HEIGHT);
                up += 1;
            }
            colors
        };
        if !(HORIZON - 50 - HEIGHT..HORIZON).contains(&y) {
            return;
        }
        let shown = (self.age - 40).clamp(0, 120);
        if shown == 0 {
            return;
        }
        for (p, column) in line.iter_mut().zip(&self.columns) {
            // Its lower edge is the bright one.
            let up = column.edge as i32 - y;
            if !(-6..HEIGHT).contains(&up) {
                continue;
            }
            let high = if up < 0 { (6 + up) * HEIGHT / 6 } else { HEIGHT - up };
            let light = high * column.folds as i32 / 256 * shown / 120;
            *p = add(*p, mix(0, COLORS[up.max(0) as usize], light, HEIGHT));
        }
    }

    /// One every ten seconds or so, somewhere above.
    fn shooting_star(&self) -> Star {
        const EVERY: u32 = 470;
        let (n, t) = ((self.frame + 200) / EVERY, ((self.frame + 200) % EVERY) as i32);
        let hash = hash(n);
        let way = if hash >> 31 == 0 { 1 } else { -1 };
        let from = ((hash >> 8) as i32 % self.width.max(1), (hash >> 20) as i32 % 40 - self.top / 2);
        let at = |t: i32| (from.0 + way * t * 6, from.1 + t * 2);
        // Gone after half a second.
        if t < 26 { Star { from: at((t - 6).max(0)), to: at(t), color: mix(0xFF_FFFF, 0x20_2040, t, 26) } } else { Star { from: (-9, i32::MIN / 2), to: (-9, i32::MIN / 2), color: 0 } }
    }

    fn moon(&self, y: i32, line: &mut [u32]) {
        let radius = 31;
        // It rises at the beginning.
        let rise = (80 - self.age).max(0);
        let (cx, cy) = (self.width / 2 + sine(self.frame / 9, 40), 40 + sine(self.frame / 7, 3) + rise * rise / 40);
        let dy = y - cy;
        // Its glow, brighter with the bass.
        let glow = radius + 12 + self.levels[2] as i32 / 32;
        if dy.abs() < glow {
            for dx in -glow..=glow {
                let d = dx * dx + dy * dy;
                if (radius * radius..glow * glow).contains(&d)
                    && let Some(p) = usize::try_from(cx + dx).ok().and_then(|x| line.get_mut(x))
                {
                    *p = add(*p, mix(0x38_2868, 0, d - radius * radius, glow * glow - radius * radius));
                }
            }
        }
        // Gaps that widen towards the bottom.
        if dy.abs() > radius || (dy > 2 && (dy - 2) % 7 < 1 + dy / 8) {
            return;
        }
        let color = mix(0x90_F0FF, 0x50_30D0, dy + radius, 2 * radius);
        for dx in -radius..=radius {
            if dx * dx + dy * dy <= radius * radius {
                let crater = |x: i32, y: i32, r: i32| (dx - x) * (dx - x) + (dy - y) * (dy - y) <= r * r;
                let dark = crater(-12, -14, 5) || crater(9, -20, 3) || crater(16, -5, 4);
                put(line, cx + dx, if dark { mix(color, 0, 1, 4) } else { color });
            }
        }
    }

    fn logo(&self, y: i32, line: &mut [u32]) {
        let (small, large, width, height) = logo_size(self.width);
        // The whole name floats, and the drum makes it hop.
        let drum = self.levels[3] as i32;
        let y = y - 24 - sine(self.frame, 4) + drum / 80;
        if !(-40..height + 4).contains(&y) {
            return;
        }
        let x0 = (self.width - width) / 2 + sine(self.frame * 2 / 3, 6);
        // Now and then a wave runs through it.
        let wave = sine((self.frame % 900).min(128), 9);
        let x0 = x0 + sine((y + 1000) as u32 * 5 + self.frame * 4, wave);
        // And a light over it.
        let shine = (self.frame % 260) as i32 * 5 - 40;
        // One after the other falls into its place and bounces.
        let fallen = |i: usize| {
            let t = self.age - 18 - i as i32 * 3;
            let up = match t {
                ..0 => return None,
                0..16 => (16 - t) * (16 - t) / 2,
                16..64 => sine((t as u32 - 16) * 8 % 128, (64 - t) / 5),
                _ => 0,
            };
            Some((up, (40 - t).clamp(0, 24)))
        };
        let words = x0 + (MARK.0 + 5) * small;
        // Both words together are as high as the tube.
        let below = height + 1 - 7 * large;
        // It stands out of the screen: the sides first, then the front.
        for depth in (0..4).rev() {
            let side = |deep: i32| mix(0x70_1880, 0x20_0830, depth - 1, deep);
            let mut dots = |bits: u32, count: i32, size: i32, left: i32, row: i32, color: u32| {
                for column in (0..count).filter(|c| bits >> (count - 1 - c) & 1 == 1) {
                    for x in left + column * size..left + (column + 1) * size {
                        let away = (x - x0 + row - shine).abs();
                        put(line, x, if depth == 0 && away < 12 { mix(0xFF_FFFF, color, away, 12) } else { color });
                    }
                }
            };
            if depth < 3 && let Some((up, new)) = fallen(0) {
                let row = y - depth + up;
                if (0..height).contains(&row) {
                    // The rays answer to the drum.
                    let ray = mix(0xF0_8020, 0xFF_E0A0, drum, 255);
                    for (part, color) in TUBE.iter().zip([0xE8_E8FF, ray]) {
                        let color = if depth == 0 { mix(color, 0xFF_FFFF, new, 24) } else { side(1) };
                        dots(part[(row / small) as usize], 32, small, x0 + depth, row, color);
                    }
                }
            }
            for (word, size, top, first) in [(&FLYBACK[..], small, -2, 1), (&MERIDIAN[..], large, below, 1 + FLYBACK.len())] {
                let is_large = size == large && top > 0;
                if !is_large && depth == 3 {
                    continue;
                }
                let mut left = words + depth;
                for (i, letter) in word.iter().enumerate() {
                    let (x, count) = (left, letter_width(letter));
                    left += (count + GAPS[is_large as usize]) * size;
                    let Some((up, new)) = fallen(first + i) else { continue };
                    let row = y - top - depth + up;
                    if !(0..7 * size).contains(&row) {
                        continue;
                    }
                    let color = match depth {
                        0 if is_large => mix(sunset(row * 256 / (7 * size) - self.frame as i32 * 2), 0xFF_FFFF, new, 24),
                        0 => mix(0xE8_E8FF, 0xFF_FFFF, new, 24),
                        _ => side(if is_large { 2 } else { 1 }),
                    };
                    dots(letter[(row / size) as usize].into(), count, size, x, row, color);
                }
            }
        }
    }

    /// What is new, from below to above.
    fn changes(&self, y: i32, line: &mut [u32]) {
        let open = (self.age - 50).clamp(0, 30);
        let y = y - sine(self.frame / 23, 2);
        let half = self.half();
        let middle = self.width / 2 + self.drift();
        // Two lines whose colours run, as on a C64: they open from the middle.
        if y == BOX.start - 3 || y == BOX.end + 2 {
            for i in -half * open / 30..half * open / 30 {
                let direction = if y < BOX.start { 3 } else { -3 };
                put(line, middle + i, sunset(i * 2 + self.frame as i32 * direction));
            }
        }
        if !BOX.contains(&y) || open == 0 {
            return;
        }
        // Dark glass.
        for x in middle - half..middle + half {
            if let Some(p) = usize::try_from(x).ok().and_then(|x| line.get_mut(x)) {
                *p = mix(*p, 0x04_0010, open * 4, 150);
            }
        }
        let at = y - BOX.start + self.above;
        let Some(row) = usize::try_from(at.div_euclid(PITCH)).ok().and_then(|n| *self.rows.get(n)?) else { return };
        // Out of the dark and back into it.
        let light = (y - BOX.start + 1).min(BOX.end - y).min(12) * open / 30;
        let ink = |color| mix(0x04_0010, color, light, 12);
        let (x, at) = (middle - half + 4, at.rem_euclid(PITCH));
        match row {
            Row::Heading(words) => text(line, middle - words.len() as i32 * 4, at, words.as_bytes(), |_| ink(HEADING)),
            Row::Point(words) | Row::More(words) => {
                if matches!(row, Row::Point(_)) {
                    small_text(line, x, at, b">", ink(POINT));
                }
                small_text(line, x + 2 * SMALL as i32, at, words.as_bytes(), ink(TEXT));
            }
        }
    }

    /// It comes in from below, all goes out above, and then again. Once for a frame, as this reads all of the text.
    fn find_rows(&mut self) {
        let height = BOX.end - BOX.start;
        let columns = self.letters - 2;
        let all = rows(columns).count() as i32 * PITCH + height;
        let way = (self.since.saturating_sub(50) / 2 % all as u32) as i32 - height;
        // Above the first row there is nothing.
        let first = way.div_euclid(PITCH).max(0);
        self.above = way - first * PITCH;
        self.rows = [None; ROWS];
        self.rows.iter_mut().zip(rows(columns).skip(first as usize)).for_each(|(to, row)| *to = Some(row));
    }

    /// Half of the dark glass.
    fn half(&self) -> i32 {
        (self.letters * SMALL / 2) as i32 + 4
    }

    /// Slowly to and fro, as far as a TV set shows it: it hides a twentieth at each side.
    fn drift(&self) -> i32 {
        sine(self.frame / 31, (self.width / 2 - self.half() - self.width / 20).clamp(0, 16))
    }

    /// A polished floor with a grid that comes closer; it lights up with the bass.
    fn ground(&self, y: i32, line: &mut [u32]) {
        let depth = y + 1;
        if y == 0 {
            line.fill(0xFF_60C0);
            return;
        }
        let far = |depth: i32| (1800 / depth + (self.frame / 2 % 32) as i32) / 32;
        let level = 40 + depth * 5 + self.levels[2] as i32 / 4;
        let color = mix(0x18_0030, 0xF0_38E0, level.min(255), 255);
        let sky = mix(0x20_0838, 0x08_0010, depth.min(60), 60);
        // The sky upside down, pressed together, and moved like water.
        let mut mirror = [0; MAX_WIDTH];
        let mirror = &mut mirror[..line.len()];
        self.sky(self.horizon() - 1 - depth * 3, mirror);
        let bend = sine((depth * 14) as u32 + self.frame * 3, 1 + depth / 12);
        let across = far(depth) != far(depth + 1);
        let column = |x: i32| ((x - self.width / 2) * 12).div_euclid(depth + 6) / 8;
        let mut here = column(0);
        for (x, p) in line.iter_mut().enumerate() {
            let next = column(x as i32 + 1);
            let along = core::mem::replace(&mut here, next) != next;
            *p = if across || along {
                color
            } else {
                let seen = usize::try_from(x as i32 + bend).ok().and_then(|x| mirror.get(x)).copied().unwrap_or(0);
                add(sky, mix(0, seen, (90 - depth).max(0), 150))
            };
        }
    }

    fn scroller(&self, y: i32, line: &mut [u32]) {
        const SIZE: i32 = 2;
        let base = 197;
        if !(base - 8..base + 8 * SIZE + 8).contains(&y) {
            return;
        }
        let length = SCROLLER.len() as u32 * 8 * SIZE as u32;
        // Begins at the right edge, each time the screen comes.
        let start = self.since % (length + self.width as u32);
        for x in 0..self.width {
            let row = y - base - self.columns[x as usize].swing as i32;
            let at = start as i32 - self.width + x;
            if !(0..8 * SIZE + 1).contains(&row) || !(0..length as i32).contains(&at) {
                continue;
            }
            let lit = |row: i32, at: i32| {
                let (character, column) = (at / SIZE / 8, at / SIZE % 8);
                (0..8 * SIZE).contains(&row) && at >= 0 && glyph(SCROLLER[character as usize], row / SIZE) >> column & 1 == 1
            };
            if lit(row, at) {
                line[x as usize] = mix(0xFF_FF90, 0xFF_7030, row, 8 * SIZE);
            } else if lit(row - 1, at - 1) {
                line[x as usize] = 0;
            }
        }
    }
}

impl Star {
    fn draw(&self, y: i32, line: &mut [u32]) {
        let ((x0, y0), (x1, y1)) = (self.from, self.to);
        if y < y0.min(y1) || y > y0.max(y1) {
            return;
        }
        // The part of the way that lies in this line.
        let x = |y: i32| if y1 == y0 { x1 } else { x0 + (x1 - x0) * (y - y0) / (y1 - y0) };
        let (a, b) = if y0 == y1 { (x0, x1) } else { (x(y), x(if y == y1 { y } else { y + (y1 - y0).signum() })) };
        for x in a.min(b).max(0)..=a.max(b).min(line.len() as i32 - 1) {
            put(line, x, self.color);
        }
    }
}

fn glyph(c: u8, row: i32) -> u8 {
    c.checked_sub(b' ').and_then(|c| FONT.get(c as usize * 8 + row as usize)).copied().unwrap_or(0)
}

/// How many small letters fit side by side, with room to move.
fn letters(width: i32) -> usize {
    ((width * 9 / 10 - 16) / SMALL as i32).clamp(12, COLUMNS as i32) as usize
}

/// As `text`, in small letters.
fn small_text(line: &mut [u32], x: i32, row: i32, text: &[u8], color: u32) {
    let Some(row) = usize::try_from(row).ok().filter(|r| *r < 8) else { return };
    for (column, c) in text.iter().enumerate() {
        let bits = c.checked_sub(b' ').and_then(|c| SMALL_FONT.get(c as usize)).map_or(0, |g| g[row]);
        for i in (0..SMALL).filter(|i| bits >> i & 1 == 1) {
            put(line, x + (column * SMALL + i) as i32, color);
        }
    }
}

/// The line `row` of a text, which begins at `x`.
fn text(line: &mut [u32], x: i32, row: i32, text: &[u8], color: impl Fn(usize) -> u32) {
    if !(0..8).contains(&row) {
        return;
    }
    for (column, &c) in text.iter().enumerate() {
        let bits = glyph(c, row);
        for i in (0..8).filter(|i| bits >> i & 1 == 1) {
            put(line, x + column as i32 * 8 + i, color(column));
        }
    }
}

fn put(line: &mut [u32], x: i32, color: u32) {
    if let Some(p) = usize::try_from(x).ok().and_then(|x| line.get_mut(x)) {
        *p = color;
    }
}

fn add(a: u32, b: u32) -> u32 {
    [16, 8, 0].iter().fold(0, |color, shift| color | ((a >> shift & 255) + (b >> shift & 255)).min(255) << shift)
}

/// From `a` to `b` by `part`/`of`.
const fn mix(a: u32, b: u32, part: i32, of: i32) -> u32 {
    const fn one(a: u32, b: u32, shift: u32, part: i32, of: i32) -> u32 {
        let (a, b) = ((a >> shift & 255) as i32, (b >> shift & 255) as i32);
        ((a + (b - a) * part / of) as u32) << shift
    }
    one(a, b, 16, part, of) | one(a, b, 8, part, of) | one(a, b, 0, part, of)
}

/// A round of warm colours, 256 steps.
fn sunset(at: i32) -> u32 {
    const COLORS: [u32; 4] = [0xFF_F060, 0xFF_8020, 0xF0_2080, 0xB0_50FF];
    let at = at & 255;
    let i = at as usize / 64;
    mix(COLORS[i], COLORS[(i + 1) % 4], at % 64, 64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Any screen at any time, also after months and with sizes nobody has.
    #[test]
    fn draws_every_size() {
        for (width, height) in [(720, 480), (720, 576), (1280, 720), (256, 240), (384, 288), (720, 240), (1920, 1080), (100, 60), (639, 240)] {
            for frame in [0, 1, 77, 1000, 12_345, 1 << 31, u32::MAX] {
                let mut pixels = vec![u32::MAX; width * height];
                Scene::new((width, height), frame, frame, Sound { levels: [255; VOICES], bars: [Bar { now: 255, peak: 255 }; BARS] }).draw(0, pixels.chunks_mut(width));
                assert!(pixels.iter().all(|&p| p <= 0xFF_FFFF));
            }
        }
    }

    /// The text for the newest version was written, and hardly a point needs two rows on a TV set.
    #[test]
    fn changes_fit() {
        assert_eq!(CHANGES.lines().next(), Some(concat!("=VERSION ", env!("CARGO_PKG_VERSION"))));
        assert_eq!(CHANGES.lines().nth(1), Some(format!("=\"{}\"", crate::release().to_uppercase()).as_str()));
        for line in CHANGES.lines() {
            assert!(line.is_ascii() && line.starts_with(['=', '*']) && line.len() > 1 && !line.ends_with(' '), "{line}");
        }
        let long: Vec<&str> = CHANGES.lines().filter(|l| l.starts_with('*') && l.len() - 1 > letters(360) - 2).collect();
        assert!(long.len() * 10 < CHANGES.lines().count(), "{long:#?}");
    }

    /// On every screen each word is there, no row is too long, and the rows that are drawn are those that come.
    #[test]
    fn rows_are_whole() {
        for width in [256, 320, 360, 384, 639] {
            let columns = letters(width) - 2;
            let all: Vec<Row> = rows(columns).collect();
            let mut words = String::new();
            for row in &all {
                let (Row::Heading(text) | Row::Point(text) | Row::More(text)) = row;
                assert!(text.len() <= columns, "{text}");
                words += text;
                words.push(' ');
            }
            assert!(words.split_whitespace().eq(CHANGES.lines().flat_map(|l| l[1..].split_whitespace())), "{width}");
            let height = BOX.end - BOX.start;
            let round = (all.len() as i32 * PITCH + height) as u32;
            for way in 0..round + 9 {
                let scene = Scene::new((width as usize, 240), 0, 50 + way * 2, Sound::default());
                for y in 0..height {
                    let at = y - height + (way % round) as i32;
                    let want = usize::try_from(at.div_euclid(PITCH)).ok().and_then(|n| all.get(n));
                    let (row, line) = ((y + scene.above).div_euclid(PITCH), (y + scene.above).rem_euclid(PITCH));
                    assert_eq!(usize::try_from(row).ok().and_then(|n| scene.rows[n]).as_ref(), want, "{width} {way} {y}");
                    assert_eq!(line, at.rem_euclid(PITCH));
                }
            }
        }
    }

    #[test]
    fn slices_join() {
        let (width, height) = (720, 576);
        let mut scene = Scene::new((width, height), 500, 500, Sound { levels: [100; VOICES], bars: [Bar { now: 100, peak: 150 }; BARS] });
        let mut whole = vec![0; width * height];
        scene.draw(0, whole.chunks_mut(width));
        let mut parts = vec![0; width * height];
        for (i, part) in parts.chunks_mut(width * 7).enumerate() {
            scene.draw(i * 7, part.chunks_mut(width));
        }
        assert!(whole == parts);
    }

    /// No pixel stays bright: that would burn in.
    #[test]
    fn nothing_stays() {
        let (width, height) = (360, 288);
        let frames: Vec<u32> = (0..60).map(|i| i * 397).collect();
        let mut sum = vec![0; width * height];
        for &frame in &frames {
            let mut pixels = vec![0; width * height];
            Scene::new((width, height), frame, frame, Sound::default()).draw(0, pixels.chunks_mut(width));
            for (sum, p) in sum.iter_mut().zip(pixels) {
                *sum += p >> 8 & 255;
            }
        }
        let (at, most) = sum.iter().enumerate().max_by_key(|(_, s)| **s).unwrap();
        let most = most / frames.len() as u32;
        assert!(most < 190, "{most} on average at {},{}", at % width, at / width);
    }
}
