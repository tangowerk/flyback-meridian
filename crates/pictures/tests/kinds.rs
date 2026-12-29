//! Every kind of file shows the same made-up picture (files/make.sh), also turned, made smaller, cut off and damaged.

use std::sync::Arc;

use luneo_beam_pictures::{Axis, Canvas, Decoder, Goal, Levels, Picture, look};

const SIZE: (usize, usize) = (91, 61);

macro_rules! files {
    ($($name:literal $off:literal,)*) => { &[$(($name, include_bytes!(concat!("files/", $name)), $off),)*] };
}

/// With how much the colours may be off in the mean.
const FILES: &[(&str, &[u8], f32)] = files! {
    "plain.jpg" 1.5, "restarts.jpg" 4.0, "progressive.jpg" 3.0, "scans.jpg" 1.5, "cmyk.jpg" 3.0,
    "turned2.jpg" 1.5, "turned3.jpg" 1.5, "turned4.jpg" 1.5, "turned5.jpg" 1.5, "turned6.jpg" 1.5, "turned7.jpg" 1.5, "turned8.jpg" 1.5,
    "plain.png" 0.0, "passes.png" 0.0, "alpha.png" 0.0, "plain.gif" 4.0, "passes.gif" 4.0, "plain.bmp" 0.0, "short.bmp" 5.0,
    "deep.iff" 0.0, "ham.iff" 9.0, "planes.iff" 14.0,
};

fn wanted(x: usize, y: usize) -> [u8; 3] {
    if (8..32).contains(&x) && (8..24).contains(&y) { [240, 240, 40] } else { [(x * 255 / 90) as u8, (y * 255 / 60) as u8, 100] }
}

fn read(data: &[u8], goal: Goal, room: usize) -> Result<Picture, &'static str> {
    let mut decoder = Decoder::new(Arc::new(data.to_vec()), goal, room)?;
    let mut steps = 0;
    while !decoder.step() {
        steps += 1;
        assert!(steps < 100_000, "it never ends");
    }
    decoder.finish()
}

/// Where a pixel of the turned file belongs in the picture.
fn turned(name: &str, x: usize, y: usize, (w, h): (usize, usize)) -> (usize, usize) {
    match name.strip_prefix("turned").map(|n| n.as_bytes()[0]) {
        Some(b'2') => (w - 1 - x, y),
        Some(b'3') => (w - 1 - x, h - 1 - y),
        Some(b'4') => (x, h - 1 - y),
        Some(b'5') => (y, x),
        Some(b'6') => (h - 1 - y, x),
        Some(b'7') => (h - 1 - y, w - 1 - x),
        Some(b'8') => (y, w - 1 - x),
        _ => (x, y),
    }
}

/// How far it is from the picture in the mean, `by` pixels for each.
fn off(name: &str, p: &Picture, by: usize) -> f32 {
    let (w, h) = (SIZE.0.div_ceil(by), SIZE.1.div_ceil(by));
    let mut sum = 0;
    for y in 0..h {
        for x in 0..w {
            let (to_x, to_y) = turned(name, x, y, (w, h));
            let is = p.pixels[to_y * p.width + to_x];
            let (mut should, mut count) = ([0; 3], 0);
            for (x, y) in (0..by * by).map(|i| (x * by + i % by, y * by + i / by)).filter(|(x, y)| *x < SIZE.0 && *y < SIZE.1) {
                wanted(x, y).iter().zip(&mut should).for_each(|(c, to)| *to += *c as u32);
                count += 1;
            }
            sum += is.iter().zip(should).map(|(is, s)| (*is as u32).abs_diff(s / count)).sum::<u32>();
        }
    }
    sum as f32 / (w * h * 3) as f32
}

#[test]
fn all_kinds_show_the_same() {
    for (name, data, most) in FILES {
        let p = read(data, Goal::Screen, 1 << 20).unwrap_or_else(|e| panic!("{name}: {e}"));
        let across = matches!(name.as_bytes()[6], b'5'..=b'8') && name.starts_with("turned");
        assert_eq!((p.width, p.height), if across { (SIZE.1, SIZE.0) } else { SIZE }, "{name}");
        assert_eq!((p.width, p.height), (p.head.width, p.head.height), "{name}");
        assert_eq!(look(data), Ok(p.head), "{name}");
        assert!(!p.damaged && p.art == !name.ends_with("jpg"), "{name}");
        let off = off(name, &p, 1);
        assert!(off <= *most, "{name}: {off}");
    }
}

#[test]
fn less_memory_gives_less_of_it() {
    for (name, data, _) in FILES {
        let mut last = SIZE.0 + 1;
        for by in [2, 4, 8] {
            // Just enough for this size, and what a progressive one has to keep.
            let blocks = if matches!(*name, "progressive.jpg" | "scans.jpg") { 300 * ((8 / by) * (8 / by) * 2 + 8) } else { 0 };
            let Ok(p) = read(data, Goal::Fine, SIZE.0.div_ceil(by) * SIZE.1.div_ceil(by) * 3 + blocks) else { panic!("{name}") };
            assert!(p.width < last && p.width * p.height * 3 <= SIZE.0 * SIZE.1 * 3 / by / by + 400 + blocks, "{name}: {} at {by}", p.width);
            last = p.width;
            assert_eq!(p.head.width * p.head.height, SIZE.0 * SIZE.1, "{name}");
            let by = p.head.width.max(p.head.height).div_ceil(p.width.max(p.height));
            // Those with passes take one pixel of some, and at edges light isn't the mean of numbers.
            let off = off(name, &p, by);
            assert!(off < 16.0, "{name}: {off} at {by}");
        }
        assert!(read(data, Goal::Fine, 0).is_err());
    }
}

/// A made-up BMP of 24 bits.
fn bmp(width: usize, height: usize, pixel: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
    let mut data = b"BM".to_vec();
    for n in [0, 0, 54, 40, width as u32, height as u32, 24 << 16 | 1, 0, 0, 0, 0, 0, 0] {
        data.extend(n.to_le_bytes());
    }
    for y in (0..height).rev() {
        let row = data.len();
        data.extend((0..width).flat_map(|x| {
            let [r, g, b] = pixel(x, y);
            [b, g, r]
        }));
        data.resize(row + (width * 3).next_multiple_of(4), 0);
    }
    data
}

#[test]
fn large_ones_are_just_large_enough() {
    let p = read(&bmp(3000, 2000, |x, y| [(x / 12) as u8, (y / 8) as u8, 7]), Goal::Screen, 20 << 20).unwrap();
    // Four of its pixels are one: 750 of them for the 720 of the screen.
    assert_eq!((p.width, p.height, p.art), (750, 500, false));
    assert!((0..500).all(|y| (0..750).all(|x| p.pixels[y * 750 + x][0].abs_diff((x / 3) as u8) <= 1 && p.pixels[y * 750 + x][1].abs_diff((y / 2) as u8) <= 1 && p.pixels[0][2] == 7)));
    // Light adds up: black and white in turn are no grey of 127.
    let p = read(&bmp(3000, 2000, |x, _| [(x % 2 * 255) as u8; 3]), Goal::Screen, 20 << 20).unwrap();
    assert!((178..183).contains(&p.pixels[1000][0]));
}

#[test]
fn enlarged_screens_are_made_small_again() {
    let dot = |x: usize, y: usize| [(x * 7 % 256) as u8, (y * 5 % 256) as u8, ((x ^ y) % 256) as u8];
    let p = read(&bmp(1280, 800, |x, y| dot(x / 4, y / 4)), Goal::Screen, 20 << 20).unwrap();
    assert_eq!((p.width, p.height, p.head.width, p.art), (320, 200, 320, true));
    assert!((0..200).all(|y| (0..320).all(|x| p.pixels[y * 320 + x] == dot(x, y))));
}

/// Cut off anywhere, and with wrong bytes: whatever comes out, there is an end, and no crash.
#[test]
fn damaged_files_do_no_harm() {
    let mut random = 0x1234_5678_9ABC_DEFFu64;
    let mut next = move |most: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        (random >> 20) as usize % most
    };
    let (mut read_some, mut refused) = (0, 0);
    for (name, data, _) in FILES {
        let mut attempt = |data: &[u8]| {
            let _ = look(data);
            for (goal, room) in [(Goal::Screen, 4 << 20), (Goal::Fine, 5000)] {
                match read(data, goal, room) {
                    Ok(p) => {
                        assert_eq!(p.pixels.len(), p.width * p.height, "{name}");
                        read_some += 1;
                    }
                    Err(_) => refused += 1,
                }
            }
        };
        for len in (0..data.len()).step_by((data.len() / 120).max(1)) {
            attempt(&data[..len]);
        }
        for i in 0..400 {
            let mut bad = data.to_vec();
            // Half of them in the first bytes, where the sizes and tables are.
            let most = if i % 2 == 0 { bad.len().min(700) } else { bad.len() };
            for _ in 0..1 + i % 4 {
                let at = next(most);
                bad[at] = match next(4) {
                    0 => 0xFF,
                    1 => 0,
                    2 => bad[at] ^ 1 << next(8),
                    _ => next(256) as u8,
                };
            }
            attempt(&bad);
        }
    }
    assert!(read_some > 1000 && refused > 1000, "{read_some} {refused}");
}

#[test]
fn half_a_photo_is_shown() {
    let (_, data, _) = FILES[0];
    let p = read(&data[..data.len() * 3 / 4], Goal::Screen, 1 << 20).unwrap();
    assert!(p.damaged && p.pixels[10 * SIZE.0 + 10][0] > 200 && p.pixels[60 * SIZE.0 + 80] == [0; 3]);
}

fn axis(screen: usize, from: usize, size: usize, at: i32) -> Axis {
    Axis { screen, size, at, from, smooth: false, soft: 0 }
}

fn shown(canvas: &Canvas, axes: (&Axis, &Axis)) -> Vec<u32> {
    let mut all = vec![1; axes.0.screen * axes.1.screen];
    all.chunks_exact_mut(axes.0.screen).enumerate().for_each(|(y, line)| canvas.line(axes, y, line));
    all
}

#[test]
fn pixels_on_the_screen() {
    let p = read(FILES[12].1, Goal::Screen, 1 << 20).unwrap();
    let levels = Levels::default();
    // One for one, in the middle of black.
    let (x, y) = (axis(101, 91, 91, 5), axis(71, 61, 61, 5));
    let mut canvas = Canvas::new(101, 71);
    canvas.draw(&levels, &p, (&x, &y), x.seen(), y.seen());
    let all = shown(&canvas, (&x, &y));
    for (i, is) in all.iter().enumerate() {
        let (x, y) = ((i % 101).wrapping_sub(5), (i / 101).wrapping_sub(5));
        let should = if x < 91 && y < 61 { wanted(x, y) } else { [0; 3] };
        assert_eq!(*is, u32::from_be_bytes([0, should[0], should[1], should[2]]), "{x} {y}");
    }
}

/// Nothing of it is seen, on either side.
#[test]
fn beside_the_screen() {
    let p = read(FILES[12].1, Goal::Screen, 1 << 20).unwrap();
    for at in [-40_000, -200, 80, 40_000] {
        let (x, y) = (axis(80, 91, 200, at), axis(60, 61, 150, 0));
        let mut canvas = Canvas::new(80, 60);
        canvas.draw(&Levels::default(), &p, (&x, &y), x.seen(), y.seen());
        assert!(shown(&canvas, (&x, &y)).iter().all(|p| *p == 0));
        assert!(shown(&canvas, (&y, &x)).iter().all(|p| *p == 0));
    }
}

/// Going on by some pixels gives the same as drawing all of it.
#[test]
fn going_on_draws_only_the_edges() {
    let p = read(FILES[12].1, Goal::Screen, 1 << 20).unwrap();
    let levels = Levels::default();
    for smooth in [false, true] {
        let make = |at: (i32, i32)| (Axis { smooth, ..axis(80, 91, 200, at.0) }, Axis { smooth, soft: 3, ..axis(60, 61, 150, at.1) });
        let whole = |at| {
            let (x, y) = make(at);
            let mut canvas = Canvas::new(80, 60);
            canvas.draw(&levels, &p, (&x, &y), x.seen(), y.seen());
            canvas
        };
        let mut canvas = whole((-50, -50));
        let mut before = make((-50, -50));
        for at in [(-53, -50), (-60, -58), (-60, -90), (-20, -30), (0, 0), (-120, -90), (-113, -89)] {
            let (x, y) = make(at);
            let (columns, lines) = (x.seen(), y.seen());
            let old = (before.0.seen(), before.1.seen());
            for some in [columns.start..old.0.start.min(columns.end), old.0.end.max(columns.start)..columns.end] {
                canvas.draw(&levels, &p, (&x, &y), some, lines.clone());
            }
            for some in [lines.start..old.1.start.min(lines.end), old.1.end.max(lines.start)..lines.end] {
                canvas.draw(&levels, &p, (&x, &y), columns.clone(), some);
            }
            assert!(shown(&canvas, (&x, &y)) == shown(&whole(at), (&x, &y)), "{at:?}");
            before = (x, y);
        }
    }
}
