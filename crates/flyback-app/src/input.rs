//! What is held during one picture, the same for all systems.

/// Everything held. The first pad is the first player's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Input {
    pub pads: [Pad; 2],
    pub keys: Keys,
    pub mouse: Mouse,
    /// How far each player's stick is pushed, to the right and up. So far only for some of Flyback's own machines, for all others [0, 0]. As with a pad that
    /// has no stick: then the four directions of `pads` count, which are set as well when a stick goes far.
    pub sticks: [[i8; 2]; 2],
}

/// A mouse, also a controller's right stick and the pointer of a remote. A system without one doesn't look at it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mouse {
    /// How far it went during the picture, in its own steps; right and down are positive.
    pub x: i16,
    pub y: i16,
    /// Notches of its wheel during the picture; up, away from the person, is positive.
    pub wheel: i16,
    pub left: bool,
    pub right: bool,
    pub middle: bool,
}

/// Buttons of a joystick or pad, combined with `|`. The four on the right are named by their place, as makers call them differently:
/// each system lays its own buttons over them.
///
/// | here | NES | Master System | Mega Drive | SNES |
/// |---|---|---|---|---|
/// | `FIRE` (below) | B | 1 | A | B |
/// | `EAST` | A | 2 | B | A |
/// | `WEST` | | | X | Y |
/// | `NORTH` | | | Y | X |
/// | `L` / `R` | | | Z / C | L / R |
/// | `START` / `SELECT` | Start / Select | Pause | Start / Mode | Start / Select |
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pad(pub u16);

impl Pad {
    pub const UP: Pad = Pad(1);
    pub const DOWN: Pad = Pad(2);
    pub const LEFT: Pad = Pad(4);
    pub const RIGHT: Pad = Pad(8);
    /// The first button, the lowest of the four; all a C64 joystick has.
    pub const FIRE: Pad = Pad(16);
    pub const EAST: Pad = Pad(32);
    pub const WEST: Pad = Pad(64);
    pub const NORTH: Pad = Pad(128);
    /// The shoulders.
    pub const L: Pad = Pad(256);
    pub const R: Pad = Pad(512);
    pub const START: Pad = Pad(1024);
    pub const SELECT: Pad = Pad(2048);

    pub const UP_LEFT: Pad = Pad(1 | 4);
    pub const UP_RIGHT: Pad = Pad(1 | 8);
    pub const DOWN_LEFT: Pad = Pad(2 | 4);
    pub const DOWN_RIGHT: Pad = Pad(2 | 8);

    pub fn has(self, button: Pad) -> bool {
        self.0 & button.0 != 0
    }
}

impl core::ops::BitOr for Pad {
    type Output = Pad;

    fn bitor(self, other: Pad) -> Pad {
        Pad(self.0 | other.0)
    }
}

/// Keys by their USB usage (HID usage tables, page 7: 0x04 is A, 0xe1 the left shift), that is by their place on the
/// keyboard and not by what is printed on them. Each system lays its own keyboard over them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys(pub(crate) [u32; 8]);

impl Keys {
    pub fn words(&self) -> [u32; 8] {
        self.0
    }

    pub fn of_words(words: [u32; 8]) -> Self {
        Self(words)
    }

    pub fn set(&mut self, usage: u8, held: bool) {
        let (word, bit) = (&mut self.0[usage as usize / 32], 1 << (usage % 32));
        if held { *word |= bit } else { *word &= !bit }
    }

    pub fn has(&self, usage: u8) -> bool {
        self.0[usage as usize / 32] & 1 << (usage % 32) != 0
    }
}
