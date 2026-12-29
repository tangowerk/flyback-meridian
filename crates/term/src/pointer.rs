//! The mouse pointer, of dots. A dot is twice as high as wide in a picture of 640x256, as in all of this.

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
