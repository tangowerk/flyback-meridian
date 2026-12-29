//! The mouse pointer, of dots. A dot is twice as high as wide in a picture of 640x256, as in all of this.

use crate::frame::{Element, Kind};
use crate::{GROUND, Geometry, colour};
use luneo_beam_home::Ink;

/// Lines of dots, the left one in the highest of `width` bits.
pub struct Art {
    pub width: usize,
    pub rows: &'static [u16],
}

pub static POINTER: Art = Art {
    width: 12,
    rows: &[
        0b000000000000,
        0b011000000000,
        0b011110000000,
        0b011111100000,
        0b011111111000,
        0b011111111110,
        0b011111110000,
        0b011001110000,
        0b000000111000,
        0b000000111000,
        0b000000000000,
    ],
};

/// One dot more all around, so that it can be seen on everything.
pub static AROUND: Art = Art {
    width: 12,
    rows: &[
        0b111000000000,
        0b111110000000,
        0b111111100000,
        0b111111111000,
        0b111111111110,
        0b111111111111,
        0b111111111111,
        0b111111111000,
        0b111011111100,
        0b000001111100,
        0b000001111100,
    ],
};

/// It, with its tip at this pixel.
pub fn elements((x, y): (i32, i32), g: &Geometry) -> [Element; 2] {
    let (x, y) = (x.clamp(0, g.width as i32), y.clamp(0, g.height as i32));
    let across = ((g.cell + 4) / 8).max(1);
    [(&AROUND, GROUND), (&POINTER, colour(Ink::Bright))].map(|(art, colour)| Element {
        x: x - across as i32,
        y: y - g.dot as i32,
        width: (art.width * across) as i32,
        height: (art.rows.len() * g.dot) as i32,
        colour,
        kind: Kind::Art { art, across },
    })
}
