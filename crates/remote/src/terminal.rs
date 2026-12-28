//! What a terminal sends, as keys.

use alloc::{vec, vec::Vec};
use luneo_beam_shell::Key;

/// A key, and what is held besides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    pub key: Key,
    pub shift: bool,
    pub ctrl: bool,
}

/// Escape alone, if nothing follows so soon.
const ALONE_US: u64 = 50_000;
/// No sequence is longer.
const LONGEST: usize = 24;

/// Bytes come in pieces of any size.
#[derive(Default)]
pub struct Decoder {
    /// What isn't complete.
    begun: Vec<u8>,
    since: u64,
    /// The line end before this one was a carriage return.
    returned: bool,
}

fn plain(key: Key) -> Press {
    Press { key, shift: false, ctrl: false }
}

impl Decoder {
    pub fn feed(&mut self, bytes: &[u8], now: u64) -> Vec<Press> {
        let mut out = Vec::new();
        for &b in bytes {
            self.begun.push(b);
            self.since = now;
            while let Some((used, press)) = self.next() {
                self.begun.drain(..used);
                out.extend(press);
            }
        }
        out
    }

    /// Call now and then: an Escape that nothing follows.
    pub fn time(&mut self, now: u64) -> Option<Press> {
        if self.begun[..] == *b"\x1b" && now >= self.since + ALONE_US {
            self.begun.clear();
            return Some(plain(Key::Escape));
        }
        None
    }

    /// How many bytes a key took. `None`: it isn't complete.
    fn next(&mut self) -> Option<(usize, Option<Press>)> {
        let first = *self.begun.first()?;
        let returned = core::mem::replace(&mut self.returned, first == b'\r');
        let key = match first {
            b'\r' => Key::Enter,
            b'\n' if returned => return Some((1, None)),
            b'\n' => Key::Enter,
            b'\t' => Key::Tab { back: false },
            0x7F => Key::Backspace { word: false },
            0x08 => Key::Backspace { word: true },
            0x1B => return self.sequence(),
            1..=26 => return Some((1, Some(Press { key: Key::Ctrl((b'a' + first - 1) as char), shift: false, ctrl: true }))),
            0..0x20 => return Some((1, None)),
            _ => return self.letter(),
        };
        Some((1, Some(plain(key))))
    }

    fn letter(&self) -> Option<(usize, Option<Press>)> {
        match core::str::from_utf8(&self.begun) {
            Ok(text) => text.chars().next().map(|c| (c.len_utf8(), (!c.is_control()).then_some(plain(Key::Char(c))))),
            Err(e) => match e.error_len() {
                Some(n) => Some((n, None)),
                None => None,
            },
        }
    }

    fn sequence(&self) -> Option<(usize, Option<Press>)> {
        let all = &self.begun;
        match *all.get(1)? {
            b'[' | b'O' => (),
            // Alt and a letter.
            b'b' => return Some((2, Some(plain(Key::Left { word: true })))),
            b'f' => return Some((2, Some(plain(Key::Right { word: true })))),
            0x7F => return Some((2, Some(plain(Key::Backspace { word: true })))),
            // Escape, and then something else.
            _ => return Some((1, Some(plain(Key::Escape)))),
        }
        let Some(end) = all[2..].iter().position(|b| (0x40..=0x7E).contains(b)).map(|i| i + 2) else {
            return (all.len() > LONGEST).then_some((all.len(), None));
        };
        let mut numbers = vec![0u32; 1];
        for b in &all[2..end] {
            match b {
                b'0'..=b'9' => {
                    if let Some(n) = numbers.last_mut() {
                        *n = n.saturating_mul(10).saturating_add((b - b'0').into());
                    }
                }
                _ => numbers.push(0),
            }
        }
        let held = numbers.get(1).map_or(0, |n| n.saturating_sub(1));
        let (shift, ctrl) = (held & 1 != 0, held & 4 != 0);
        let word = held & 6 != 0;
        let key = match (all[end], numbers[0]) {
            (b'A', _) => Key::Up { shift },
            (b'B', _) => Key::Down { shift },
            (b'C', _) => Key::Right { word },
            (b'D', _) => Key::Left { word },
            (b'H', _) | (b'~', 1 | 7) => Key::Home,
            (b'F', _) | (b'~', 4 | 8) => Key::End,
            (b'Z', _) => Key::Tab { back: true },
            (b'M', _) if all[1] == b'O' => Key::Enter,
            (b'~', 3) => Key::Delete { word },
            (b'~', 5) => Key::PageUp,
            (b'~', 6) => Key::PageDown,
            _ => return Some((end + 1, None)),
        };
        Some((end + 1, Some(Press { key, shift, ctrl })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(bytes: &[u8]) -> Vec<Key> {
        let whole: Vec<Press> = Decoder::default().feed(bytes, 0);
        // In pieces it is the same.
        let mut d = Decoder::default();
        let pieces: Vec<Press> = bytes.iter().flat_map(|b| d.feed(&[*b], 0)).collect();
        assert_eq!(whole, pieces);
        whole.into_iter().map(|p| p.key).collect()
    }

    #[test]
    fn keys_of_a_terminal() {
        assert_eq!(keys("aü€".as_bytes()), [Key::Char('a'), Key::Char('ü'), Key::Char('€')]);
        assert_eq!(keys(b"\r\r\n\n\t\x7f\x08\x03"), [Key::Enter, Key::Enter, Key::Enter, Key::Tab { back: false }, Key::Backspace { word: false }, Key::Backspace { word: true }, Key::Ctrl('c')]);
        assert_eq!(keys(b"\x1b[A\x1bOB\x1b[1;5C\x1b[D\x1b[H\x1b[4~\x1b[3~\x1b[5~\x1b[6~\x1b[Z"), [
            Key::Up { shift: false }, Key::Down { shift: false }, Key::Right { word: true }, Key::Left { word: false }, Key::Home, Key::End, Key::Delete { word: false }, Key::PageUp, Key::PageDown,
            Key::Tab { back: true }
        ]);
        // Unknown ones, damaged letters and answers of the terminal say nothing.
        assert_eq!(keys(b"\x1b[24~\x1b[?1;2c\xffx\xc3(y\x00"), [Key::Char('x'), Key::Char('('), Key::Char('y')]);
        assert_eq!(keys(&[b"\x1b[".as_slice(), &[b'1'; 100], b"xz"].concat()).last(), Some(&Key::Char('z')));
        assert_eq!(Decoder::default().feed(b"\x1b[1;2A", 0), [Press { key: Key::Up { shift: true }, shift: true, ctrl: false }]);
    }

    #[test]
    fn escape_alone() {
        let mut d = Decoder::default();
        assert!(d.feed(b"\x1b", 10).is_empty() && d.time(20).is_none());
        assert_eq!((d.time(60_000), d.time(200_000)), (Some(plain(Key::Escape)), None));
        assert_eq!(d.feed(b"\x1bx", 0), [plain(Key::Escape), plain(Key::Char('x'))]);
    }
}
