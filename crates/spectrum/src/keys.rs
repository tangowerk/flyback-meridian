//! The keyboard: 40 keys in eight half rows, each of which is asked for by a line of the address that is low.

/// A half row and one of its five keys.
pub type Key = (u8, u8);

/// As they lie in the lines: the outer key first.
const ROWS: [[char; 5]; 8] = [
    [CAPS, 'z', 'x', 'c', 'v'],
    ['a', 's', 'd', 'f', 'g'],
    ['q', 'w', 'e', 'r', 't'],
    ['1', '2', '3', '4', '5'],
    ['0', '9', '8', '7', '6'],
    ['p', 'o', 'i', 'u', 'y'],
    [ENTER, 'l', 'k', 'j', 'h'],
    [' ', SYMBOL, 'm', 'n', 'b'],
];
pub const CAPS: char = '\u{1}';
pub const SYMBOL: char = '\u{2}';
pub const ENTER: char = '\n';

/// With Symbol Shift, as it is printed in red on them.
const RED: [(char, char); 26] = [
    ('!', '1'), ('@', '2'), ('#', '3'), ('$', '4'), ('%', '5'), ('&', '6'), ('\'', '7'), ('(', '8'), (')', '9'), ('_', '0'), ('<', 'r'), ('>', 't'), (';', 'o'), ('"', 'p'), ('^', 'h'), ('-', 'j'), ('+', 'k'), ('=', 'l'), (':', 'z'),
    ('£', 'x'), ('?', 'c'), ('/', 'v'), ('*', 'b'), (',', 'n'), ('.', 'm'), ('§', 'x'),
];

/// Where the key with this small letter, digit or one of the constants is.
pub fn key(c: char) -> Option<Key> {
    ROWS.iter().enumerate().find_map(|(row, keys)| Some((row as u8, keys.iter().position(|k| *k == c)? as u8)))
}

/// The key that has this sign in red.
pub fn red(c: char) -> Option<Key> {
    RED.iter().find(|(sign, _)| *sign == c).and_then(|(_, of)| key(*of))
}

/// What is held: a bit for each key, low as on the lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Matrix(pub [u8; 8]);

impl Default for Matrix {
    fn default() -> Self {
        Self([0x1F; 8])
    }
}

impl Matrix {
    pub fn press(&mut self, (row, bit): Key) {
        self.0[row as usize & 7] &= !(1 << (bit & 7));
    }

    pub fn press_all(&mut self, all: &[char]) {
        all.iter().filter_map(|c| key(*c)).for_each(|k| self.press(k));
    }

    /// What is on the five lines when these half rows are asked for: those whose bit is 0.
    pub fn read(&self, asked: u8) -> u8 {
        (0..8).filter(|row| asked >> row & 1 == 0).fold(0x1F, |all, row| all & self.0[row])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forty_keys() {
        assert_eq!((key('1'), key('0'), key('p'), key(ENTER), key(SYMBOL), key('b'), key('ä')), (Some((3, 0)), Some((4, 0)), Some((5, 0)), Some((6, 0)), Some((7, 1)), Some((7, 4)), None));
        assert_eq!((red('"'), red('*'), red('x')), (key('p'), key('b'), None));
        assert!(RED.iter().all(|(sign, _)| red(*sign).is_some()));
        let mut all = Matrix::default();
        all.press_all(&['a', 'g', 'p']);
        // Port FD asks for the second half row, 0 for all of them.
        assert_eq!((all.read(0xFD), all.read(0xFE), all.read(0), all.read(0xFF)), (0b0_1110, 0x1F, 0b0_1110, 0x1F));
    }
}
