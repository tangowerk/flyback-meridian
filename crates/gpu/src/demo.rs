//! A picture to choose an effect with: what games are made of, in the 16 colours and the size of a C64. Drawn for this, from
//! nobody's game.

pub const WIDTH: usize = 384;
pub const HEIGHT: usize = 272;

static FONT: &[u8; 95 * 8] = include_bytes!("../../intro/src/font8x8.bin");

const BLACK: usize = 0;
const WHITE: usize = 1;
const RED: usize = 2;
const CYAN: usize = 3;
const PURPLE: usize = 4;
const GREEN: usize = 5;
const BLUE: usize = 6;
const YELLOW: usize = 7;
const ORANGE: usize = 8;
const BROWN: usize = 9;
const PINK: usize = 10;
const GREY: usize = 12;
const LIGHT_GREEN: usize = 13;
const LIGHT_BLUE: usize = 14;
const COLOURS: [u32; 16] = [
    0x000000, 0xFFFFFF, 0x813338, 0x75CEC8, 0x8E3C97, 0x56AC4D, 0x2E2C9B, 0xEDF171, 0x8E5029, 0x553800, 0xC46C71, 0x4A4A4A, 0x7B7B7B, 0xA9FF9F, 0x706DEB,
    0xB2B2B2,
];

/// Double pixels, as in most games: 12x10 of them, by colour.
const SHIP: [&[u8; 12]; 10] = [
    b".....11.....", b".....11.....", b"....1331....", b"....1331....", b"...113311...", b"..11cccc11..", b".11cc22cc11.", b"11cc2222cc11", b"1..c8778c..1",
    b"....7..7....",
];

/// All of it.
pub fn picture() -> alloc::vec::Vec<u32> {
    let mut all = alloc::vec![0; WIDTH * HEIGHT];
    all.chunks_mut(WIDTH).enumerate().for_each(|(y, out)| line(y, out));
    all
}

/// Line `y` as 0x00RRGGBB.
pub fn line(y: usize, out: &mut [u32]) {
    for (x, p) in out.iter_mut().enumerate().take(WIDTH) {
        *p = COLOURS[colour(x, y)];
    }
}

fn colour(x: usize, y: usize) -> usize {
    // The border, as wide as a PAL set shows it.
    if !(32..352).contains(&x) || !(36..236).contains(&y) {
        return LIGHT_BLUE;
    }
    let (x, y) = (x - 32, y - 36);
    text(x, y).or_else(|| ship(x, y)).unwrap_or_else(|| match y {
        0..16 => BLACK,
        16..120 => sky(x, y - 16),
        120..160 => hills(x, y - 120),
        160..176 => [BLACK, BLUE, BROWN, 11, RED, PURPLE, ORANGE, LIGHT_BLUE, GREEN, GREY, PINK, CYAN, 15, YELLOW, LIGHT_GREEN, WHITE][x / 20],
        _ => patterns(x, y - 176),
    })
}

fn text(x: usize, y: usize) -> Option<usize> {
    const LINES: [(usize, usize, &[u8], usize); 4] =
        [(8, 4, b"SCORE 048250", WHITE), (232, 4, b"LIVES 3", YELLOW), (120, 40, b"LUNEO BEAM", WHITE), (104, 52, b"PRESS FIRE", CYAN)];
    LINES.iter().find_map(|&(left, top, text, colour)| {
        let (x, y) = (x.checked_sub(left)?, y.checked_sub(top).filter(|y| *y < 8)?);
        let bits = FONT[(text.get(x / 8)? - b' ') as usize * 8 + y];
        (bits >> (x % 8) & 1 != 0).then_some(colour)
    })
}

fn ship(x: usize, y: usize) -> Option<usize> {
    [(48, 84), (148, 100), (252, 76)].iter().find_map(|&(left, top)| {
        let (x, y) = (x.checked_sub(left)? / 2, y.checked_sub(top)? / 2);
        match *SHIP.get(y)?.get(x)? {
            b'.' => None,
            c @ b'0'..=b'9' => Some((c - b'0') as usize),
            c => Some((c - b'a') as usize + 10),
        }
    })
}

/// Four colours, dithered into each other, with stars above.
fn sky(x: usize, y: usize) -> usize {
    const BANDS: [usize; 5] = [BLACK, BLUE, PURPLE, PINK, YELLOW];
    let star = (x * 7 + y * 131).wrapping_mul(2_654_435_761) >> 7 & 1023;
    if y < 40 && star < 3 {
        return if star == 0 { WHITE } else { 15 };
    }
    let (band, part) = (y / 26, y % 26 / 7);
    let mixed = match part {
        0 => false,
        1 => (x / 2 + y).is_multiple_of(4),
        2 => (x / 2 + y).is_multiple_of(2),
        _ => !(x / 2 + y).is_multiple_of(4),
    };
    BANDS[band + mixed as usize]
}

fn hills(x: usize, y: usize) -> usize {
    let hill = |at: usize, width: usize, height: usize| {
        let off = (x % width).abs_diff(width / 2);
        at + off * off * height * 4 / (width * width)
    };
    if y >= hill(14, 160, 22) {
        if (x / 2 + y).is_multiple_of(3) { LIGHT_GREEN } else { GREEN }
    } else if y >= hill(0, 106, 26) {
        BROWN
    } else {
        YELLOW
    }
}

/// What effects have the hardest time with: single pixels and lines.
fn patterns(x: usize, y: usize) -> usize {
    let on = match x / 64 {
        0 => (x + y).is_multiple_of(2),
        1 => x.is_multiple_of(2),
        2 => y.is_multiple_of(2),
        3 => x.is_multiple_of(8) || y.is_multiple_of(8),
        _ => (x % 64).abs_diff(32).pow(2) + y.abs_diff(12).pow(2) < 121,
    };
    if on { WHITE } else { BLUE }
}
