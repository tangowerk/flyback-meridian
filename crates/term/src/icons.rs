//! Pictures of dots. A dot is twice as high as wide in a picture of 640x256, as in all of this.

use luneo_beam_home::Icon;

pub const SIZE: usize = 14;

/// Lines of dots, the left one in the highest of `width` bits.
pub struct Art {
    pub width: usize,
    pub rows: &'static [u16],
}

pub fn icon(icon: Icon) -> &'static Art {
    match icon {
        Icon::Folder => &FOLDER,
        Icon::File => &FILE,
        Icon::Game => &GAME,
        Icon::Machine => &MACHINE,
        Icon::Value => &VALUE,
    }
}

static FOLDER: Art = Art {
    width: SIZE,
    rows: &[
        0b00000000000000,
        0b01111100000000,
        0b11111110000000,
        0b11111111111110,
        0b11000000000011,
        0b11000000000011,
        0b11111111111111,
        0b11111111111111,
        0b11111111111111,
        0b11111111111111,
        0b11111111111111,
        0b11111111111111,
        0b01111111111110,
        0b00000000000000,
    ],
};

static FILE: Art = Art {
    width: SIZE,
    rows: &[
        0b01111111100000,
        0b01111111101000,
        0b01100000101100,
        0b01100000101110,
        0b01100000100000,
        0b01100000111110,
        0b01100000000110,
        0b01101111110110,
        0b01100000000110,
        0b01101111110110,
        0b01100000000110,
        0b01101111000110,
        0b01100000000110,
        0b01111111111110,
    ],
};

/// A cartridge.
static GAME: Art = Art {
    width: SIZE,
    rows: &[
        0b01111111111110,
        0b11111111111111,
        0b11000000000011,
        0b11000000000011,
        0b11000000000011,
        0b11000000000011,
        0b11000000000011,
        0b11111111111111,
        0b11111111111111,
        0b11111111111111,
        0b11111111111111,
        0b11111111111111,
        0b01101101101101,
        0b01101101101101,
    ],
};

/// A screen and its keyboard.
static MACHINE: Art = Art {
    width: SIZE,
    rows: &[
        0b01111111111110,
        0b01100000000110,
        0b01101100000110,
        0b01100110000110,
        0b01101100000110,
        0b01100000000110,
        0b01100000000110,
        0b01111111111110,
        0b00000111100000,
        0b00000000000000,
        0b11111111111111,
        0b11010101010111,
        0b10101010101011,
        0b11111111111111,
    ],
};

/// Two sliders.
static VALUE: Art = Art {
    width: SIZE,
    rows: &[
        0b00000000000000,
        0b00001110000000,
        0b00001110000000,
        0b11101110111111,
        0b11101110111111,
        0b00001110000000,
        0b00001110000000,
        0b00000000001110,
        0b00000000001110,
        0b11111111101110,
        0b11111111101110,
        0b00000000001110,
        0b00000000001110,
        0b00000000000000,
    ],
};

/// The mouse pointer, and one dot more all around, so that it can be seen on everything.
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
