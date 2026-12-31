//! The page that shows live what the controllers send: one of them as large as the screen, two beside each other.

use crate::view::{ACCENT, DIM, EDGE, INK, LETTER, LIGHT, LINE, MARKED, PANEL, View, WHITE};
use luneo_beam_usb::{Buttons, DEAD_ZONE, Link, PLAYERS, PULLED, Seat, Stick, TILTED};

/// By their bits: short, and in full.
const NAMES: [(&str, &str); Buttons::COUNT] = [
    ("Up", "Up"), ("Dn", "Down"), ("Lf", "Left"), ("Rt", "Right"), ("A", "A"), ("B", "B"), ("X", "X"), ("Y", "Y"), ("LB", "LB"), ("RB", "RB"), ("LT", "LT"), ("RT", "RT"),
    ("Bk", "Back"), ("St", "Start"), ("Gd", "Guide"), ("L3", "L3"), ("R3", "R3"), ("Sh", "Share"),
];
/// In which order they are shown, three beside each other.
const ORDER: [u8; Buttons::COUNT] = [0, 4, 8, 1, 5, 9, 2, 6, 10, 3, 7, 11, 12, 15, 14, 13, 16, 17];
const COLUMNS: i32 = 3;
const ROW: i32 = 9;
/// From the middle of a small circle to its top.
const RADIUS: i32 = 17;
/// Between two controllers.
const GAP: i32 = 8;
/// Longer than any of them takes between two reports: by radio it is mostly 8 to 15 ms.
const LONG_US: u32 = 30_000;
/// So long the page says that one was gone.
const BACK_US: u64 = 10_000_000;

fn percent(way: i16) -> i32 {
    way as i32 * 100 / i16::MAX as i32
}

pub(crate) fn view(v: &mut View, seats: &[Option<Seat>; PLAYERS], now: u64) {
    let (w, h) = v.size();
    let large = seats.iter().flatten().count() == 1;
    let (width, height) = ((w - 16).min(328), if large { (h * 7 / 8).min(240) } else { 210 });
    let (x, y) = ((w - width) / 2, (h - height) / 2);
    v.fill(x - 3, y - 3, width + 6, height + 6, PANEL);
    v.fill(x - 3, y - 3, 2, height + 6, ACCENT);
    v.fill(x + width + 1, y - 3, 2, height + 6, EDGE);
    v.text(x + 6, y + 5, ACCENT, format_args!("{}", luneo_beam_home::Sheet::Pads.title()));
    v.fill(x + 6, y + 15, width - 12, 1, LINE);
    let bottom = y + height - 12;
    let column = (width - 12 - GAP) / 2;
    for (i, seat) in seats.iter().enumerate().filter_map(|(i, s)| Some((i as i32, s.as_ref()?))) {
        if large {
            v.text_right(x + width - 6, y + 5, DIM, format_args!("player {}", i + 1));
            one(v, seat, (x + 6, y + 19, width - 12), RADIUS + 7 + (height - 210) / 2, true, now);
            v.text(x + 8, bottom - ROW - 1, DIM, format_args!("Second one: press a button"));
        } else {
            one(v, seat, (x + 6 + i * (column + GAP), y + 19, column), RADIUS, false, now);
        }
    }
    if seats.iter().all(Option::is_none) {
        for (i, words) in ["None is there.", "", "By cable: plug one in", "Without: Beam > Bluetooth"].into_iter().enumerate() {
            v.text(x + 8, y + 24 + i as i32 * 12, LIGHT, format_args!("{words}"));
        }
        v.hints(x + 8, bottom - 3, "B back");
        return;
    }
    // The hand of whoever tests is on the controller.
    let leaving = seats.iter().flatten().filter_map(|s| s.gauge.leaving(now)).max();
    if let Some(part) = leaving {
        v.fill(x + 6, bottom - 2, (width - 12) * part as i32 / 100, 11, MARKED);
    }
    v.text(x + 8, bottom, if leaving.is_some() { WHITE } else { DIM }, format_args!("Hold B to go back"));
}

/// `large`: there is room for whole names, and for the numbers of the sticks beside them.
fn one(v: &mut View, seat: &Seat, (x, y, width): (i32, i32, i32), radius: i32, large: bool, now: u64) {
    let (g, letters) = (&seat.gauge, (width / LETTER) as usize);
    match seat.name.as_str() {
        "" => v.text(x, y, WHITE, format_args!("Pad {:04x}:{:04x}", seat.id.0, seat.id.1)),
        name => v.text(x, y, WHITE, format_args!("{}", &name[..name.char_indices().nth(letters).map_or(name.len(), |(at, _)| at)])),
    };
    let y = y + ROW;
    let link = match seat.link {
        Link::Usb => "USB",
        Link::Receiver => "Receiver",
        Link::Bluetooth if letters < 16 => "BT",
        Link::Bluetooth => "Bluetooth",
    };
    let end = v.text(x, y, LIGHT, format_args!("{link}")) + LETTER;
    let (gone, silence) = (seat.gone(now), g.silence(now));
    if gone.is_none() && silence.is_none() {
        v.text(end, y, LIGHT, format_args!("{}/s", g.rate(now)));
    }
    if large && seat.returns > 0 {
        v.text_right(x + width, y, ACCENT, format_args!("{}x gone", seat.returns));
    }
    let y = y + ROW;
    let ms = |us: u32| (us + 500) / 1000;
    if let Some(gone) = gone {
        v.text(x, y, ACCENT, format_args!("gone {} s", gone / 1_000_000));
    } else if seat.returns > 0 && now < seat.back + BACK_US {
        v.text(x, y, ACCENT, format_args!("was gone {} s", seat.away.div_ceil(1_000_000)));
    } else if let Some(silence) = silence {
        v.text(x, y, DIM, format_args!("still {} s", silence / 1_000_000));
    } else if let Some(gap) = g.gap(now) {
        v.text(x, y, if gap >= LONG_US { ACCENT } else { LIGHT }, format_args!("gap {} ms", ms(gap)));
    } else if let Some(quiet) = g.quiet(now) {
        v.text(x, y, DIM, format_args!("quiet {} ms", ms(quiet)));
    }

    let (y, half) = (y + ROW + 2, width / 2);
    let across = v.round(radius);
    for (at, s, nothing, counts) in [(0, g.pad.left, TILTED, Some(g.stick)), (half, g.pad.right, DEAD_ZONE, None)] {
        let (middle, down) = (if large { x + at + across + 4 } else { x + at + half / 2 }, y + radius + 3);
        stick(v, s, (middle, down), (across, radius), nothing, counts);
        let (x, y) = if large { (middle + across + 6, down - ROW) } else { (x + at, y + 2 * radius + 9) };
        for (row, (axis, way)) in [('x', s.x), ('y', s.y)].into_iter().enumerate() {
            v.text(x, y + row as i32 * ROW, LIGHT, format_args!("{axis} {:4}", percent(way)));
        }
    }

    let y = y + 2 * radius + 9 + if large { 0 } else { 2 * ROW + 2 };
    for (row, (name, pulled)) in ["LT", "RT"].into_iter().zip(g.pad.triggers).enumerate() {
        let (y, from, long) = (y + row as i32 * ROW, x + 20, width - 20 - 3 * LETTER - 4);
        v.text(x, y, LIGHT, format_args!("{name}"));
        v.fill(from, y, long, 7, LINE);
        v.fill(from, y, long * pulled as i32 / 255, 7, if pulled >= PULLED { ACCENT } else { LIGHT });
        v.fill(from + long * PULLED as i32 / 255, y, 1, 7, WHITE);
        v.text_right(x + width, y, LIGHT, format_args!("{}", pulled as u32 * 100 / 255));
    }

    let (y, cell) = (y + 2 * ROW + 2, width / COLUMNS);
    // As many digits as fit beside the name.
    let most = 10u16.pow((cell / LETTER - if large { 5 } else { 2 }).clamp(1, 4) as u32) - 1;
    for (i, bit) in ORDER.into_iter().enumerate() {
        let (x, y) = (x + i as i32 % COLUMNS * cell, y + i as i32 / COLUMNS * ROW);
        let (held, presses) = (g.pad.buttons.0 >> bit & 1 != 0, g.presses[bit as usize]);
        if held {
            v.fill(x - 1, y - 1, cell - 1, ROW, ACCENT);
        }
        let colour = if held { INK } else if presses > 0 { LIGHT } else { DIM };
        let (short, full) = NAMES[bit as usize];
        v.text(x, y, colour, format_args!("{}", if large { full } else { short }));
        if presses > 0 {
            v.text_right(x + cell - 3, y, colour, format_args!("{}", presses.min(most)));
        }
    }
    let mut x = x;
    for number in (0..32).filter(|n| g.pad.unknown >> n & 1 != 0).take(letters / 4) {
        x = v.text(x, y + Buttons::COUNT as i32 / COLUMNS * ROW, ACCENT, format_args!("#{} ", number + 1));
    }
}

/// Its way in a circle around `x`, `y`; in the inner one it counts for nothing. `counts`: what games get of it.
fn stick(v: &mut View, s: Stick, (x, y): (i32, i32), (across, radius): (i32, i32), nothing: u32, counts: Option<Buttons>) {
    let inner = radius * nothing as i32 / i16::MAX as i32;
    v.ring((x, y), (across, radius), LIGHT);
    v.ring((x, y), (v.round(inner), inner), DIM);
    if let Some(counts) = counts {
        let (side, end) = (across + 2, radius + 2);
        for (way, x, y, width, height) in [(Buttons::UP, x - 3, y - end - 1, 7, 2), (Buttons::DOWN, x - 3, y + end, 7, 2), (Buttons::LEFT, x - side - 1, y - 3, 2, 7), (Buttons::RIGHT, x + side, y - 3, 2, 7)] {
            v.fill(x, y, width, height, if counts.has(way) { ACCENT } else { LINE });
        }
    }
    let to = |way: i16, most: i32| way as i32 * most / i16::MAX as i32;
    v.fill(x + to(s.x, across) - 1, y + to(s.y, radius) - 1, 3, 3, WHITE);
}
