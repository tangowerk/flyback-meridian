//! How a picture lies on the screen, and which mode suits it best.
//!
//! Every mode is 4:3, whatever its pixels are. A photo gets the most lines there are. A drawing or a screen of an old machine gets a mode in
//! which each of its lines is one, two or more whole ones, and as many pixels wide as fits its shape: a TV set draws lines, across it draws a wave.

use luneo_beam_pictures::{Axis, Head};
use luneo_beam_proto::Mode;

/// In the order in which one goes through them.
pub const MODES: [&str; 6] = ["576i50", "480i60", "288p50", "240p60", "288p50-320", "240p60-320"];
/// For photos.
pub const PHOTO: u8 = 0;

#[derive(Clone, Copy)]
pub struct Screen {
    pub width: usize,
    pub height: usize,
    pub interlaced: bool,
    pub clock: u32,
    pub ticks: u32,
}

impl Screen {
    pub fn of(mode: u8) -> Self {
        let mode = Mode::from_name(MODES[mode as usize % MODES.len()]).unwrap_or(Mode::SCART_576I50);
        let t = mode.timing();
        let half_lines = t.v[3] as u32 * 2 + t.interlaced as u32;
        // Twice, because of the half lines.
        Self { width: mode.width(), height: mode.height(), interlaced: t.interlaced, clock: t.clock_khz * 2000, ticks: t.h[3] as u32 * half_lines }
    }

    /// Pictures in a second.
    pub fn rate(&self) -> u32 {
        (self.clock + self.ticks / 2) / self.ticks
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Fit {
    Whole,
    /// No black beside it.
    Fill,
    /// Every pixel of the file is a line high.
    Dots,
}

impl Fit {
    pub const ALL: [(Self, &str); 3] = [(Self::Whole, "Whole picture"), (Self::Fill, "Fills the screen"), (Self::Dots, "1:1")];
}

/// Steps of going nearer, in percent: those for photos, and whole ones.
pub const LEVELS: [[usize; 7]; 2] = [[100, 150, 200, 300, 400, 600, 800], [100, 200, 300, 400, 500, 600, 800]];

/// A photo keeps a little away from the edges, which a TV set hides.
const SEEN: f32 = 0.95;
/// So much wrong in its shape is less of a fault than pixels of different widths.
const WRONG: f32 = 0.075;
const LARGEST: f32 = 30_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub mode: u8,
    pub fit: Fit,
    pub level: u8,
    /// Where on the screen its first pixel is.
    pub at: (i32, i32),
}

/// How many pixels of the screen one of the picture is wide, if it is as high as one line.
fn wide(head: &Head, screen: &Screen) -> f32 {
    head.pixel.0 as f32 / head.pixel.1 as f32 * (3 * screen.width) as f32 / (4 * screen.height) as f32
}

fn round(v: f32) -> usize {
    (v + 0.5) as usize
}

/// The next whole number, if it is near.
fn near(v: f32) -> Option<f32> {
    let whole = round(v).max(1) as f32;
    ((whole - v).abs() <= v * WRONG).then_some(whole)
}

/// Pixels of the screen for one of the picture, of something drawn: all of it is on the screen. `None`: it has too many.
fn whole(head: &Head, screen: &Screen) -> Option<(f32, f32)> {
    let wide = wide(head, screen);
    (1..=screen.height / head.height.max(1)).rev().find_map(|lines| {
        let exact = lines as f32 * wide;
        let fits = |across: &f32| head.width as f32 * across <= screen.width as f32 + 0.5;
        near(exact).filter(fits).or(Some(exact).filter(fits)).map(|across| (across, lines as f32))
    })
}

/// What a picture is like in a mode, by how much of the screen it uses and what is wrong with it. From 25 on it can be left there.
fn mark(head: &Head, art: bool, mode: u8) -> i32 {
    let screen = Screen::of(mode);
    if !art {
        return if screen.interlaced { 50 } else { 0 };
    }
    let Some((across, lines)) = whole(head, &screen) else { return 0 };
    let exact = lines * wide(head, &screen);
    let mut mark = (lines * head.height as f32 / screen.height as f32).max(across * head.width as f32 / screen.width as f32 * 0.9) * 100.0;
    if near(across) == Some(across) {
        mark -= (across - exact).abs() / exact * 100.0;
    } else {
        // Some of its pixels are wider than others: with two of the screen for each nobody sees it.
        mark -= if across < 1.0 { 60.0 } else if across < 1.5 { 25.0 } else { 5.0 };
    }
    if screen.interlaced {
        mark -= 30.0;
    }
    mark as i32
}

pub fn suits(head: &Head, art: bool, mode: u8) -> bool {
    mark(head, art, mode) >= 25
}

pub fn best(head: &Head, art: bool) -> u8 {
    if !art || (0..MODES.len() as u8).all(|m| mark(head, art, m) <= 0) {
        return PHOTO;
    }
    (0..MODES.len() as u8).rev().max_by_key(|m| mark(head, art, *m)).unwrap_or(PHOTO)
}

/// Its size on the screen.
pub fn size(head: &Head, art: bool, mode: u8, fit: Fit, level: u8) -> (usize, usize) {
    let screen = Screen::of(mode);
    let (w, h) = (head.width as f32, head.height as f32);
    let wide = wide(head, &screen);
    let (down, across) = (screen.height as f32 / h, screen.width as f32 / (w * wide));
    let zoom = LEVELS[art as usize][level as usize % LEVELS[0].len()] as f32 / 100.0;
    let (x, y) = match fit {
        Fit::Whole if art && let Some(whole) = whole(head, &screen) => whole,
        Fit::Whole => {
            let y = down.min(across) * SEEN;
            (y * wide, y)
        }
        Fit::Fill => {
            let y = down.max(across);
            (y * wide, y)
        }
        Fit::Dots => (if art { near(wide).unwrap_or(wide) } else { wide }, 1.0),
    };
    let most = zoom.min(LARGEST / (w * x)).min(LARGEST / (h * y));
    (round(w * x * most).max(1), round(h * y * most).max(1))
}

/// What there is of it goes to a place as near to `at` as it can be without black where the picture could be; in the middle if it is smaller.
pub fn place(size: (usize, usize), mode: u8, at: (i32, i32)) -> (i32, i32) {
    let screen = Screen::of(mode);
    let one = |screen: usize, size: usize, at: i32| {
        let free = screen as i32 - size as i32;
        if free >= 0 { free / 2 } else { at.clamp(free, 0) }
    };
    (one(screen.width, size.0, at.0), one(screen.height, size.1, at.1))
}

/// The middle of the screen shows the same as before.
pub fn keep_middle(old: (usize, usize), look: &Look, new: (usize, usize), mode: u8) -> (i32, i32) {
    let (before, now) = (Screen::of(look.mode), Screen::of(mode));
    let one = |was: usize, screen: usize, old: usize, at: i32, new: usize| {
        let middle = (was as i64 / 2 - at as i64) * new as i64 / old.max(1) as i64;
        (screen as i64 / 2 - middle) as i32
    };
    (one(before.width, now.width, old.0, look.at.0, new.0), one(before.height, now.height, old.1, look.at.1, new.1))
}

/// For the picture as it was read, `from` pixels.
pub fn axes(art: bool, from: (usize, usize), size: (usize, usize), look: &Look) -> (Axis, Axis) {
    let screen = Screen::of(look.mode);
    // Lines that are doubled don't flicker, and those of a drawing are to stay sharp.
    let soft = match (screen.interlaced, art) {
        (true, false) => 3,
        (true, true) if size.1 < from.1 * 2 => 2,
        _ => 0,
    };
    (
        Axis { screen: screen.width, size: size.0, at: look.at.0, from: from.0, smooth: !art, soft: 0 },
        Axis { screen: screen.height, size: size.1, at: look.at.1, from: from.1, smooth: !art, soft },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(width: usize, height: usize, pixel: (u8, u8)) -> Head {
        Head { kind: "", width, height, pixel, exact: true }
    }

    #[test]
    fn old_machines_get_whole_lines() {
        for (w, h, pixel, mode, size) in [
            (320, 200, (1, 1), "240p60-320", (320, 200)), (320, 240, (1, 1), "240p60-320", (320, 240)), (256, 192, (1, 1), "240p60-320", (256, 192)), (256, 240, (1, 1), "240p60-320", (256, 240)),
            (320, 256, (1, 1), "288p50", (640, 256)), (384, 272, (1, 1), "288p50", (720, 272)), (640, 256, (1, 2), "288p50", (640, 256)), (640, 200, (1, 2), "288p50", (640, 200)),
            (160, 200, (2, 1), "240p60-320", (320, 200)), (640, 512, (1, 1), "576i50", (640, 512)), (640, 480, (1, 1), "576i50", (640, 480)), (640, 400, (1, 1), "576i50", (640, 400)),
            (320, 512, (2, 1), "576i50", (640, 512)), (16, 16, (1, 1), "288p50-320", (240, 288)),
        ] {
            let head = head(w, h, pixel);
            let best = best(&head, true);
            assert_eq!((MODES[best as usize], super::size(&head, true, best, Fit::Whole, 0)), (mode, size), "{w}x{h}");
            // In a slide show behind photos.
            assert!(suits(&head, true, PHOTO), "{w}x{h}: {}", mark(&head, true, PHOTO));
        }
        assert_eq!(best(&head(1024, 768, (1, 1)), true), PHOTO);
    }

    #[test]
    fn shapes_are_right() {
        for mode in 0..MODES.len() as u8 {
            let screen = Screen::of(mode);
            for (w, h) in [(4000, 3000), (3000, 4000), (1000, 1000), (9000, 500), (100, 100), (1, 65_000), (65_000, 1)] {
                let head = head(w, h, (1, 1));
                for fit in Fit::ALL {
                    for level in 0..7 {
                        let (x, y) = size(&head, false, mode, fit.0, level);
                        assert!((1..=30_001).contains(&x) && (1..=30_001).contains(&y));
                        let shape = (x as f32 / screen.width as f32 * 4.0) / (y as f32 / screen.height as f32 * 3.0);
                        assert!(x.min(y) < 60 || (shape * h as f32 / w as f32 - 1.0).abs() < 0.02, "{w}x{h} {mode} {fit:?}: {x}x{y}");
                        assert!(fit.0 != Fit::Fill || x.min(y) < 300 || x + 1 >= screen.width && y + 1 >= screen.height);
                        assert!(fit.0 != Fit::Whole || level > 0 || x <= screen.width && y <= screen.height);
                    }
                }
            }
        }
    }

    #[test]
    fn modes_are_those_of_the_list() {
        for (i, name) in MODES.iter().enumerate() {
            let (screen, mode) = (Screen::of(i as u8), Mode::from_name(name).unwrap());
            assert_eq!((screen.width, screen.height), (mode.width(), mode.height()));
            assert!((screen.ticks as f64 / screen.clock as f64 * 1e9 - mode.period_ns() as f64).abs() < 2.0, "{name}");
            assert_eq!(screen.rate(), if name.contains("50") { 50 } else { 60 });
        }
    }
}
