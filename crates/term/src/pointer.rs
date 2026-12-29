//! The mouse pointer, of dots. A dot is twice as high as wide in a picture of 640x256, as in all of this.

use crate::frame::{Element, Kind};
use crate::{GROUND, Geometry, colour};
use alloc::{vec, vec::Vec};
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

/// It as a picture of its own, 0xAARRGGBB, for whoever moves it without drawing anything anew.
pub struct Image {
    pub width: usize,
    pub pixels: Vec<u32>,
    /// Where its tip is in it.
    pub tip: (i32, i32),
}

pub fn image(g: &Geometry) -> Image {
    // Away from the edge, where the tip would be moved.
    let [around, inside] = elements((g.cell as i32, 2 * g.dot as i32), g);
    let (x, y) = (around.x, around.y);
    let (width, height) = (around.width as usize, around.height as usize);
    let mut pixels = vec![0; width * height];
    for e in [around, inside] {
        let Kind::Art { art, across } = e.kind else { continue };
        for (i, p) in pixels.iter_mut().enumerate() {
            let (column, row) = (i % width / across, i / width / g.dot);
            if art.rows[row] >> (art.width - 1 - column) & 1 != 0 {
                *p = 0xFF00_0000 | e.colour;
            }
        }
    }
    Image { width, pixels, tip: (g.cell as i32 - x, 2 * g.dot as i32 - y) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Strip;
    use luneo_beam_proto::Mode;

    #[test]
    fn the_image_is_what_is_drawn() {
        for name in ["576i50", "240p60-256", "480i60"] {
            let g = Geometry::new(Mode::from_name(name).unwrap(), name == "480i60");
            let (image, strip) = (image(&g), Strip::new(g));
            let at = (100, 60);
            for y in 0..image.pixels.len() / image.width {
                let mut line = vec![0; g.width];
                strip.draw_over(Some(at), (at.1 - image.tip.1) as usize + y, &mut line);
                let first = (at.0 - image.tip.0) as usize;
                assert_eq!(line[first..first + image.width], image.pixels[y * image.width..][..image.width], "{name} {y}");
            }
            assert!(image.pixels.len() <= 64 * 64);
        }
    }
}
