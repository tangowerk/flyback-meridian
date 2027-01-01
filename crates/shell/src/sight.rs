//! The words in a picture, as far as Flyback itself has written them: its menu, its apps and the shell all have the letters of `flyback_term`, and those look the same in
//! every picture. What a game paints with letters of its own isn't read here.

use crate::work::pause;
use alloc::{collections::BTreeMap, format, string::String, vec, vec::Vec};
use flyback_term::font::{COUNT, DOTS, Font, char_at, in_the_menu};

/// Colours that letters may have in one picture: the most frequent ones.
const COLOURS: usize = 24;
/// A run of letters with fewer that are any isn't one: it is a piece of a picture that looks like it.
const LEAST: usize = 2;
/// Pixels that may be between two letters beside their own gap.
const LOOSE: usize = 5;
/// Letters of a line.
const LONGEST: usize = 200;

/// A line of the picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub text: String,
    /// It stands on another ground than most: what is chosen looks so.
    pub marked: bool,
    /// Its middle.
    pub x: usize,
    pub y: usize,
}

struct Hit {
    x: usize,
    c: char,
}

/// Letters of one size and colour side by side.
struct Run {
    x: usize,
    y: usize,
    end: usize,
    height: usize,
    text: String,
    ground: u32,
    sure: usize,
}

/// A letter's lines, and which one it is.
type Shapes = Vec<([u32; DOTS], char)>;

fn shapes(width: usize) -> Shapes {
    let font = Font::new(width, 1);
    let mut all: Shapes = (1..COUNT as u8).map(|n| (core::array::from_fn(|y| font.mask(n, y)), char_at(n))).collect();
    if width.is_multiple_of(DOTS) {
        let wide = |bits: u8| (0..width).filter(|x| bits >> (x * DOTS / width) & 1 != 0).fold(0u32, |all, x| all | 1 << x);
        all.extend((1..COUNT as u8).filter_map(|n| Some((in_the_menu(n)?.map(wide), char_at(n)))));
    }
    all.retain(|s| s.0 != [0; DOTS]);
    all.sort_by_key(|s| s.0);
    all.dedup_by_key(|s| s.0);
    all
}

/// How far apart red, green and blue may be in what is one colour.
const NEAR: u32 = 3;
/// Less than that between letters and their ground: they lie behind a page of the menu, in its shadow.
const SHADOW: u32 = 48;

fn apart(a: u32, b: u32) -> u32 {
    [16, 8, 0].iter().map(|by| (a >> by & 0xFF).abs_diff(b >> by & 0xFF)).max().unwrap_or(0)
}

fn is_near(a: u32, b: u32) -> bool {
    apart(a, b) <= NEAR
}

/// One bit for each pixel that has this colour.
struct Plane {
    words: usize,
    rows: Vec<u64>,
}

impl Plane {
    fn of(pixels: &[u32], width: usize, colour: u32) -> Self {
        // One more, so that whoever reads across an edge finds something.
        let words = width.div_ceil(64) + 1;
        let mut rows = vec![0u64; words * (pixels.len() / width)];
        for (line, row) in pixels.chunks_exact(width).zip(rows.chunks_exact_mut(words)) {
            for (x, p) in line.iter().enumerate() {
                row[x / 64] |= u64::from(is_near(*p, colour)) << (x % 64);
            }
        }
        Self { words, rows }
    }

    fn row(&self, y: usize) -> &[u64] {
        &self.rows[y * self.words..][..self.words]
    }
}

fn bits(row: &[u64], x: usize, width: usize) -> u32 {
    let (at, by) = (x / 64, x % 64);
    let both = row[at] as u128 | (row.get(at + 1).copied().unwrap_or(0) as u128) << 64;
    (both >> by) as u32 & (u64::MAX >> (64 - width)) as u32
}

/// From top to bottom. `pixels`: 0xRRGGBB.
pub async fn read(pixels: &[u32], width: usize) -> Vec<Row> {
    let height = pixels.len() / width.max(1);
    if width < 64 || height < DOTS {
        return Vec::new();
    }
    let mut counts = BTreeMap::new();
    pixels.iter().for_each(|p| *counts.entry(p & 0xFF_FFFF).or_insert(0usize) += 1);
    let mut colours: Vec<(usize, u32)> = counts.into_iter().map(|(c, n)| (n, c)).filter(|c| c.0 > 20).collect();
    colours.sort_unstable_by(|a, b| b.cmp(a));
    // For a TV set each colour is mixed from a few that are almost the same.
    let mut kept: Vec<(usize, u32)> = Vec::new();
    for c in colours {
        if kept.len() < COLOURS && !kept.iter().any(|k| is_near(k.1, c.1)) {
            kept.push(c);
        }
    }
    let colours = kept;
    // Letters are as wide as the screen has room for, 40 or 80 of them or a whole number of pixels for each dot.
    let widths = (6..=24).chain([32]).filter(|w| w * 20 <= width);
    let fonts: Vec<(usize, Shapes)> = widths.map(|w| (w, shapes(w))).collect();
    let mut runs: Vec<Run> = Vec::new();
    for &(_, colour) in &colours {
        let plane = Plane::of(pixels, width, colour);
        for dot in 1..=4 {
            for y in 0..(height + 1).saturating_sub(DOTS * dot) {
                let lines: [&[u64]; DOTS] = core::array::from_fn(|i| plane.row(y + i * dot));
                let is_drawn = lines.iter().filter(|l| l.iter().any(|w| *w != 0)).count() >= 4;
                if !is_drawn || (1..dot).any(|d| (0..DOTS).any(|i| plane.row(y + i * dot + d) != lines[i])) {
                    continue;
                }
                let any: Vec<u64> = (0..plane.words).map(|w| lines.iter().fold(0, |all, l| all | l[w])).collect();
                for (wide, font) in fonts.iter().filter(|f| f.0 <= 24 * dot && f.0 * 2 >= 5 * dot) {
                    let hits = hits(&lines, &any, width, *wide, font);
                    gather(&hits, *wide, |text, x, end, sure| {
                        // What there is most of around the letters.
                        let cell = pixels[y * width..].chunks(width).take(DOTS * dot).flat_map(|l| &l[x..end.min(width)]);
                        let mut around = BTreeMap::new();
                        cell.map(|p| p & 0xFF_FFFF).filter(|p| !is_near(*p, colour)).for_each(|p| *around.entry(p).or_insert(0usize) += 1);
                        let ground = around.into_iter().max_by_key(|a| a.1).map_or(colour, |a| a.0);
                        let ground = colours.iter().map(|c| c.1).find(|c| is_near(*c, ground)).unwrap_or(ground);
                        if apart(ground, colour) < SHADOW {
                            return;
                        }
                        runs.push(Run { x, y, end, height: DOTS * dot, text, ground, sure });
                    });
                }
            }
            pause().await;
        }
    }
    rows(runs, width)
}

fn hits(lines: &[&[u64]; DOTS], any: &[u64], width: usize, wide: usize, font: &Shapes) -> Vec<Hit> {
    let mut all = Vec::new();
    let mut x = 0;
    while x + wide <= width {
        let now = bits(any, x, wide);
        if now == 0 {
            x += wide;
            continue;
        }
        // A letter has its gap at the right.
        if x == 0 || bits(any, x - 1, 1) == 0 {
            let cell = core::array::from_fn(|i| bits(lines[i], x, wide));
            if let Ok(at) = font.binary_search_by_key(&cell, |s| s.0) {
                all.push(Hit { x, c: font[at].1 });
                x += wide;
                continue;
            }
        }
        x += 1;
    }
    all
}

fn gather(hits: &[Hit], wide: usize, mut run: impl FnMut(String, usize, usize, usize)) {
    let mut from = 0;
    while from < hits.len() {
        // How far apart the letters of a word are.
        let step = hits[from..].windows(2).map(|h| h[1].x - h[0].x).next().filter(|s| *s <= wide + LOOSE).unwrap_or(wide);
        let (mut text, mut last) = (String::from(hits[from].c), from);
        for (i, hit) in hits.iter().enumerate().skip(from + 1) {
            let gap = (hit.x - hits[last].x + step / 2) / step;
            if gap > 2 {
                break;
            }
            if gap == 2 {
                text.push(' ');
            }
            text.push(hit.c);
            last = i;
        }
        let sure = text.chars().filter(|c| c.is_alphanumeric()).count();
        if sure > 0 {
            run(text, hits[from].x, hits[last].x + wide, sure);
        }
        from = last + 1;
    }
}

/// Side by side what stands so. A piece of a letter may look like another one: the longest run is right.
fn rows(mut runs: Vec<Run>, width: usize) -> Vec<Row> {
    runs.sort_by_key(|r| core::cmp::Reverse((r.sure, r.height)));
    let mut kept: Vec<Run> = Vec::new();
    for run in runs {
        let covers = |k: &Run| run.x < k.end && k.x < run.end && run.y < k.y + k.height && k.y < run.y + run.height;
        // A single letter or a number is one beside others of its kind.
        let is_sure = run.sure >= LEAST || kept.iter().any(|k| k.y == run.y && k.height == run.height);
        if is_sure && !kept.iter().any(covers) {
            kept.push(run);
        }
    }
    kept.sort_by_key(|r| (r.y + r.height / 2, r.x));
    let mut lines: Vec<Vec<Run>> = Vec::new();
    for run in kept {
        match lines.last_mut() {
            Some(line) if run.y + run.height / 2 < line[0].y + line[0].height => line.push(run),
            _ => lines.push([run].into()),
        }
    }
    let mut grounds = BTreeMap::new();
    lines.iter().for_each(|l| *grounds.entry(l[0].ground).or_insert(0) += 1);
    let most = grounds.into_iter().max_by_key(|g| g.1).filter(|g| g.1 > 1).map(|g| g.0);
    lines.iter_mut().map(|line| {
        line.sort_by_key(|r| r.x);
        let text = line.iter().map(|r| r.text.trim()).collect::<Vec<_>>().join("  ");
        let (x, end) = (line[0].x, line.iter().map(|r| r.end).max().unwrap_or(width));
        Row { text: text.chars().take(LONGEST).collect(), marked: most.is_some_and(|m| m != line[0].ground), x: (x + end) / 2, y: line[0].y + line[0].height / 2 }
    }).collect()
}

/// For whoever can't see it. What stands on a ground of its own has a `>`.
pub fn told(rows: &[Row]) -> String {
    rows.iter().map(|r| format!("{}{}\n", if r.marked { "> " } else { "  " }, r.text)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::{future::Future, pin::pin, task::{Context, Poll, Waker}};
    use flyback_term::{letter, letters};
    use std::{println, time::Instant};

    fn now<T>(work: impl Future<Output = T>) -> T {
        let mut work = pin!(work);
        loop {
            if let Poll::Ready(done) = work.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
                return done;
            }
        }
    }

    /// As menu and apps write: `gap` pixels more between two letters.
    fn write(pixels: &mut [u32], width: usize, (x, y): (usize, usize), (across, down, gap): (usize, usize, usize), ink: u32, text: &str) {
        let font = letters();
        for (i, c) in text.chars().enumerate() {
            for (row, bits) in font[letter(c) as usize].iter().enumerate() {
                for column in (0..8).filter(|n| bits >> n & 1 != 0) {
                    for dy in 0..down {
                        let from = (y + row * down + dy) * width + x + i * (8 * across + gap) + column * across;
                        pixels[from..][..across].fill(ink);
                    }
                }
            }
        }
    }

    #[test]
    fn a_page_of_the_menu() {
        let (width, height) = (720, 576);
        let mut pixels: Vec<u32> = (0..width * height).map(|i| if i % width > 600 { (i * 7919) as u32 & 0xFF_FFFF } else { 0x10_1838 }).collect();
        for y in 100..120 {
            pixels[y * width + 90..][..480].fill(0x20_3070);
        }
        write(&mut pixels, width, (100, 30), (4, 4, 2), 0xFF_A020, "Sound");
        write(&mut pixels, width, (100, 102), (2, 2, 1), 0xFF_FFFF, "Volume");
        write(&mut pixels, width, (500, 102), (2, 2, 1), 0xFF_A020, "60");
        write(&mut pixels, width, (100, 132), (2, 2, 1), 0xB0_B8D0, "Tick while letters appear");
        write(&mut pixels, width, (540, 132), (2, 2, 1), 0xFF_A020, "1");
        write(&mut pixels, width, (100, 162), (2, 2, 0), 0xB0_B8D0, "Größe (x 2), ganz.");
        write(&mut pixels, width, (100, 400), (1, 2, 0), 0xB0_B8D0, "small ones, too: 12%");
        let all = now(read(&pixels, width));
        assert_eq!(told(&all), "  Sound\n> Volume  60\n  Tick while letters appear  1\n  Größe (x 2), ganz.\n  small ones, too: 12%\n");
    }

    #[test]
    fn nothing_where_nothing_is() {
        for seed in [1u32, 77, 4711] {
            let mut n = seed;
            let pixels: Vec<u32> = (0..320 * 200).map(|_| { n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); [0, 0xFFFFFF, 0xFF0000][(n >> 16) as usize % 3] }).collect();
            assert_eq!(told(&now(read(&pixels, 320))), "");
        }
        assert_eq!(now(read(&[], 0)), []);
        assert_eq!(now(read(&[0; 64], 64)), []);
    }

    /// For a TV set the lower bits of each colour change from pixel to pixel, and a letter may be wide and low.
    #[test]
    fn mixed_colours() {
        for (width, across, down) in [(720, 2, 2), (720, 2, 1), (320, 1, 1)] {
            let mut pixels = vec![0x28_1808u32; width * 60];
            for (i, c) in "Keep it".chars().enumerate() {
                let shape = flyback_term::letters()[flyback_term::letter(c) as usize];
                for (y, x) in (0..DOTS * down).flat_map(|y| (0..DOTS * across).map(move |x| (y, x))) {
                    if shape[y / down] >> (x / across) & 1 != 0 {
                        pixels[(10 + y) * width + 20 + i * DOTS * across + x] = 0xFC_A820;
                    }
                }
            }
            pixels.chunks_mut(width).enumerate().for_each(|(y, line)| flyback_proto::dither(line, y, false));
            let all = now(read(&pixels, width));
            assert_eq!(all.iter().map(|r| (r.text.as_str(), r.marked)).collect::<Vec<_>>(), [("Keep it", false)], "{width} {across} {down}");
        }
    }

    /// SIGHT=FILE.ppm says what stands in a picture.
    #[test]
    #[ignore = "by hand"]
    fn look() {
        for name in std::env::var("SIGHT").unwrap().split(' ') {
            let data = std::fs::read(name).unwrap();
            let head: Vec<&[u8]> = data.splitn(4, |b| b.is_ascii_whitespace()).collect();
            let number = |b: &[u8]| core::str::from_utf8(b).unwrap().parse::<usize>().unwrap();
            let (width, height) = (number(head[1]), number(head[2]));
            let pixels: Vec<u32> = data[data.len() - width * height * 3..].chunks(3).map(|p| (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect();
            let begun = Instant::now();
            let all = now(read(&pixels, width));
            println!("== {name} {width}x{height} {:?}\n{}", begun.elapsed(), told(&all));
        }
    }
}
