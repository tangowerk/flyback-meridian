//! What is held during one picture, the same for all systems.

/// Everything held. The first pad is the first player's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Input {
    pub pads: [Pad; 2],
    pub keys: Keys,
}

/// Buttons of a joystick or pad, combined with `|`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pad(pub u16);

impl Pad {
    pub const UP: Pad = Pad(1);
    pub const DOWN: Pad = Pad(2);
    pub const LEFT: Pad = Pad(4);
    pub const RIGHT: Pad = Pad(8);
    /// The first button; all a C64 joystick has.
    pub const FIRE: Pad = Pad(16);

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
pub struct Keys([u32; 8]);

impl Keys {
    pub fn set(&mut self, usage: u8, held: bool) {
        let (word, bit) = (&mut self.0[usage as usize / 32], 1 << (usage % 32));
        if held { *word |= bit } else { *word &= !bit }
    }

    pub fn has(&self, usage: u8) -> bool {
        self.0[usage as usize / 32] & 1 << (usage % 32) != 0
    }
}
