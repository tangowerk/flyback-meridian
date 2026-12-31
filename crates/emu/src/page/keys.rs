use crate::{Input, Pad};

/// What a remote, a keyboard and a controller have in common.
pub mod button {
    pub const LEFT: u16 = 1;
    pub const RIGHT: u16 = 1 << 1;
    pub const UP: u16 = 1 << 2;
    pub const DOWN: u16 = 1 << 3;
    pub const OK: u16 = 1 << 4;
    pub const CLOSE: u16 = 1 << 5;
    pub const VIEW: u16 = 1 << 6;
    pub const FORTH: u16 = 1 << 7;
    pub const BACK: u16 = 1 << 8;
    pub const SPACE: u16 = 1 << 9;
    pub const END: u16 = 1 << 10;
    pub const LOUDER: u16 = 1 << 11;
    pub const SOFTER: u16 = 1 << 12;
    pub const REPEATED: u16 = LEFT | RIGHT | UP | DOWN | FORTH | BACK | LOUDER | SOFTER;
}

const KEYS: [(u8, u16); 16] = {
    use button::*;
    [
        (0x50, LEFT), (0x4F, RIGHT), (0x52, UP), (0x51, DOWN), (0x28, OK), (0x58, OK), (0x2A, CLOSE), (0x2B, VIEW), (0x4E, FORTH), (0x4B, BACK), (0x2C, SPACE), (0x29, END), (0x57, LOUDER), (0x30, LOUDER), (0x56, SOFTER), (0x38, SOFTER),
    ]
};
const PADS: [(Pad, u16); 11] = {
    use button::*;
    [
        (Pad::LEFT, LEFT), (Pad::RIGHT, RIGHT), (Pad::UP, UP), (Pad::DOWN, DOWN), (Pad::FIRE, OK), (Pad::EAST, CLOSE), (Pad::SELECT, VIEW), (Pad::NORTH, VIEW), (Pad::START, SPACE), (Pad::L, SOFTER), (Pad::R, LOUDER),
    ]
};

/// In pictures: until it begins, and between two.
const REPEAT: (u16, u16) = (20, 4);

/// What was pressed in this picture, not what is held.
#[derive(Clone, Copy, Debug, Default)]
pub struct Taps {
    pub held: u16,
    pub since: u16,
    pub keys: [u32; 8],
}

impl Taps {
    /// The buttons, and the keys of a keyboard that went down.
    pub fn press(&mut self, input: &Input) -> (u16, crate::Keys) {
        let keys = KEYS.iter().filter(|(key, _)| input.keys.has(*key)).map(|(_, b)| b);
        let pads = PADS.iter().filter(|(pad, _)| input.pads.iter().any(|p| p.has(*pad))).map(|(_, b)| b);
        let now = keys.chain(pads).chain(input.mouse.right.then_some(&button::CLOSE)).chain(input.mouse.left.then_some(&button::OK)).fold(0, |all, b| all | b);
        let mut new = now & !self.held;
        self.since = if now == self.held { self.since.saturating_add(1) } else { 0 };
        if self.since >= REPEAT.0 && (self.since - REPEAT.0).is_multiple_of(REPEAT.1) {
            new |= now & button::REPEATED;
        }
        let keys = input.keys.words();
        let down = core::array::from_fn(|i| keys[i] & !self.keys[i]);
        (self.held, self.keys) = (now, keys);
        (new, crate::Keys::of_words(down))
    }
}
