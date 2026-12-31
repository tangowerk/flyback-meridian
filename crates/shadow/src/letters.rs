//! Capitals out of lines with round corners, drawn for this: for titles, at any size.

use alloc::vec::Vec;

use crate::math::{P2, p2};
use crate::sheet::Sheet;
use crate::solid::Frame;

/// Each letter in a field of 4 by 6: lines through points, a digit for x and one for y. With `(` its corners are round.
fn lines(c: char) -> &'static str {
    match c.to_ascii_uppercase() {
        'A' => "(00 06 46 40,03 43",
        'B' => "00 06,(06 36 33 03,(03 43 40 00",
        'C' => "(46 06 00 40",
        'D' => "00 06,(06 46 40 00",
        'E' => "(46 06 00 40,03 33",
        'F' => "(46 06 00,03 33",
        'G' => "(46 06 00 40 43 23",
        'H' => "00 06,40 46,03 43",
        'I' => "00 06",
        'J' => "(46 40 00 02",
        'K' => "00 06,46 03 40",
        'L' => "(06 00 40",
        'M' => "00 06 22 46 40",
        'N' => "00 06 40 46",
        'O' | '0' => "(26 46 40 00 06 26",
        'P' => "00 06,(06 46 43 03",
        'Q' => "(26 46 40 00 06 26,31 40",
        'R' => "00 06,(06 46 43 03,23 40",
        'S' | '5' => "(46 06 03 43 40 00",
        'T' => "06 46,26 20",
        'U' => "(06 00 40 46",
        'V' => "06 20 46",
        'W' => "06 10 24 30 46",
        'X' => "06 40,00 46",
        'Y' => "06 23 46,23 20",
        'Z' => "06 46 00 40",
        '1' => "05 16 10",
        '2' => "(06 46 43 03 00 40",
        '3' => "(06 46 43 13,(43 40 00",
        '4' => "36 02 42,34 30",
        '6' => "(46 06 00 40 43 03",
        '7' => "06 46 10",
        '8' => "(23 43 46 06 03 23,(23 43 40 00 03 23",
        '9' => "(43 03 06 46 40 00",
        '!' => "06 02,00 00",
        '.' => "00 00",
        ',' => "11 00",
        ':' => "04 04,01 01",
        '-' => "03 33",
        '\'' => "06 05",
        '/' => "00 46",
        _ => "",
    }
}

fn wide(c: char) -> f32 {
    match c {
        ' ' => 2.4,
        'I' | 'i' | '!' | '.' | ':' | '\'' => 0.0,
        '1' | ',' => 1.0,
        '-' => 3.0,
        _ => 4.0,
    }
}

/// Between two letters.
const GAP: f32 = 1.9;

/// How wide a line is if its letters are 1 high.
pub fn width(text: &str) -> f32 {
    (text.chars().map(|c| wide(c) + GAP).sum::<f32>() - GAP).max(0.0) / 6.0
}

/// A line with round ends, as one polygon.
fn capsule(frame: &Frame, sheet: &mut Sheet, a: P2, b: P2, r: f32) {
    // Of a quarter of a circle: along the line, and to its side.
    const HALF: f32 = core::f32::consts::FRAC_1_SQRT_2;
    const ROUND: [(f32, f32); 5] = [(0.0, 1.0), (0.3827, 0.9239), (HALF, HALF), (0.9239, 0.3827), (1.0, 0.0)];
    let way = if a == b { p2(r, 0.0) } else { (b - a).unit() * r };
    let side = p2(-way.y, way.x);
    // Small ones do with fewer corners.
    let step = if r * frame.zoom * frame.rows() as f32 / 3.0 < 4.0 { 2 } else { 1 };
    let quarter = |at: P2, way: P2, side: P2| ROUND.iter().step_by(step).map(move |(x, y)| at + way * *x + side * *y);
    let back = way * -1.0;
    frame.add(sheet, quarter(b, way, side).chain(quarter(b, side * -1.0, way)).chain(quarter(a, back, side * -1.0)).chain(quarter(a, side, back)));
}

/// One letter, its lower left corner at `at`, `high` high; lines are `thick` in parts of that. It belongs to the shape that is being made.
pub fn letter(sheet: &mut Sheet, frame: &Frame, c: char, at: P2, high: f32, thick: f32) {
    let r = high * thick / 2.0;
    for line in lines(c).split(',').filter(|l| !l.is_empty()) {
        let (is_round, line) = line.strip_prefix('(').map_or((false, line), |l| (true, l));
        let points: Vec<P2> = line.split(' ').map(|p| {
            let p = p.as_bytes();
            at + p2((p[0] - b'0') as f32, (p[1] - b'0') as f32) * (high / 6.0)
        }).collect();
        let mut path = Vec::with_capacity(points.len() * 6);
        for (i, p) in points.iter().enumerate() {
            if !is_round || i == 0 || i + 1 == points.len() {
                path.push(*p);
                continue;
            }
            // From a point before the corner to one behind it, in an arc.
            let (a, b) = (points[i - 1] - *p, points[i + 1] - *p);
            let far = (high * 0.27).min(a.length() * 0.5).min(b.length() * 0.5);
            let (a, b) = (*p + a.unit() * far, *p + b.unit() * far);
            path.extend((0..=6).map(|k| k as f32 / 6.0).map(|t| a.mix(*p, t).mix(p.mix(b, t), t)));
        }
        path.windows(2).for_each(|p| capsule(frame, sheet, p[0], p[1], r));
    }
}

/// A line of text around `middle`. `rise`: for each letter by its number, how much of it is there already, and it comes from below.
pub fn text(sheet: &mut Sheet, frame: &Frame, text: &str, middle: P2, high: f32, thick: f32, rise: impl Fn(usize) -> f32) {
    let mut at = middle - p2(width(text) * high / 2.0, high / 2.0);
    for (i, c) in text.chars().enumerate() {
        let there = rise(i);
        if there > 0.0 {
            letter(sheet, frame, c, at - p2(0.0, (1.0 - there) * high * 0.5), high * there.min(1.3), thick);
        }
        at.x += (wide(c) + GAP) * high / 6.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_as_thick_as_they_should_be() {
        let frame = Frame::new(720, 576);
        // A letter of one line, 192 pixels high and 38.4 thick, and one with corners: an L is two lines.
        for (c, high, wide) in [('I', 192.0, 0.0), ('L', 192.0, 120.0)] {
            let mut sheet = Sheet::default();
            letter(&mut sheet, &frame, c, p2(-0.3, -0.4), 1.0, 0.2);
            sheet.ink(crate::sheet::Ink::WHITE);
            let mut rows = std::vec![0; 720 * 576];
            sheet.print(&mut rows, 720, 0, &mut crate::sheet::Work::default());
            let got = rows.iter().map(|v| *v as f32 / 255.0).sum::<f32>();
            // Pixels are a bit wider than high: 180 across are 192 down.
            let (r, across) = (19.2f32, 180.0 / 192.0);
            let long = (high + wide * 192.0 / 180.0) * 2.0 * r * across + core::f32::consts::PI * r * r * across;
            assert!((got / long - 1.0).abs() < 0.06, "{c}: {got} of {long}");
        }
    }

    #[test]
    fn all_letters_are_there() {
        let frame = Frame::new(720, 576);
        for c in ('A'..='Z').chain('0'..='9').chain("!.,:-'/".chars()) {
            let mut sheet = Sheet::default();
            letter(&mut sheet, &frame, c, P2::default(), 1.0, 0.1);
            assert!(sheet.is_begun(), "{c}");
        }
        assert!((width("AB") - 9.9 / 6.0).abs() < 1e-5 && width("") == 0.0);
    }
}
