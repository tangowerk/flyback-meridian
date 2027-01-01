//! What a terminal sends, as keys.

use alloc::{string::String, vec, vec::Vec};
use flyback_shell::{Key, MOST_PASTED};

/// A key, and what is held besides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    pub key: Key,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Came {
    Press(Press),
    /// Not typed, but from the clipboard of the PC, with line ends as they are here.
    Paste(String),
}

/// Escape alone, if nothing follows so soon.
const ALONE_US: u64 = 50_000;
/// Parts of an answer may come further apart, over a slow line.
const ANSWER_US: u64 = 400_000;
/// No sequence is longer, and no answer of a terminal.
const LONGEST: usize = 24;
/// Around what is pasted, once a terminal was asked for it (`?2004h`).
const PASTE: &[u8] = b"\x1b[200~";
const PASTED: &[u8] = b"\x1b[201~";
/// The end of it can't be so late, or nobody could type any more.
const LATE_US: u64 = 5_000_000;
const LONGEST_ANSWER: usize = 300;
/// More answers than questions nobody needs.
const MOST_ANSWERS: usize = 16;

/// Bytes come in pieces of any size.
#[derive(Default)]
pub struct Decoder {
    /// Another computer has the keys: every one of them means something, also those the shell doesn't know.
    pub raw: bool,
    /// Whoever has the keys wants to have what is pasted in one piece. Otherwise it comes as if it was typed.
    pub whole: bool,
    /// What came of it until now.
    paste: Option<Vec<u8>>,
    /// The terminal was asked something: what looks like an answer is no key, and waits in `answers`.
    pub asks: bool,
    pub answers: Vec<Vec<u8>>,
    /// What isn't complete.
    begun: Vec<u8>,
    since: u64,
    /// The line end before this one was a carriage return.
    returned: bool,
}

fn plain(key: Key) -> Press {
    Press { key, shift: false, ctrl: false, alt: false }
}

/// As a text has it: a terminal sends a carriage return for each line, and nothing in it may be an order.
fn text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n").replace('\r', "\n");
    text.chars().filter(|c| matches!(c, '\n' | '\t') || !c.is_control()).collect()
}

impl Decoder {
    pub fn feed(&mut self, bytes: &[u8], now: u64) -> Vec<Came> {
        let mut out = Vec::new();
        for &b in bytes {
            self.since = now;
            if let Some(paste) = &mut self.paste {
                paste.push(b);
                if paste.ends_with(PASTED) {
                    paste.truncate(paste.len() - PASTED.len());
                    out.extend(self.pasted());
                } else if paste.len() > MOST_PASTED + PASTED.len() {
                    // Too much for everybody: enough of it stays to see that, and the end.
                    paste.drain(MOST_PASTED + 1..=MOST_PASTED + 1);
                }
                continue;
            }
            self.begun.push(b);
            if self.whole && self.begun == PASTE {
                self.begun.clear();
                self.paste = Some(Vec::new());
                continue;
            }
            while let Some((used, press)) = self.next() {
                let bytes: Vec<u8> = self.begun.drain(..used).collect();
                if self.asks && press.is_none() && bytes[0] == 0x1B && self.answers.len() < MOST_ANSWERS {
                    self.answers.push(bytes);
                }
                out.extend(press.map(Came::Press));
            }
        }
        out
    }

    fn pasted(&mut self) -> Option<Came> {
        self.paste.take().map(|p| Came::Paste(text(&p)))
    }

    /// Call now and then: an Escape that nothing follows, or something pasted without an end.
    pub fn time(&mut self, now: u64) -> Option<Came> {
        if self.paste.is_some() && now >= self.since + LATE_US {
            return self.pasted();
        }
        if self.begun[..] == *b"\x1b" && now >= self.since + if self.asks { ANSWER_US } else { ALONE_US } {
            self.begun.clear();
            return Some(Came::Press(plain(Key::Escape)));
        }
        None
    }

    /// From now on everything is a key again.
    pub fn stop_asking(&mut self) -> Vec<Vec<u8>> {
        self.asks = false;
        if matches!(self.begun[..], [0x1B, b'P' | b'_' | b']', ..]) {
            self.begun.clear();
        }
        core::mem::take(&mut self.answers)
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
            0x08 if !self.raw => Key::Backspace { word: true },
            0x1B => return self.sequence(),
            1..=26 => return Some((1, Some(Press { ctrl: true, ..plain(Key::Ctrl((b'a' + first - 1) as char)) }))),
            // Ctrl+Space, and Ctrl with \ ] ^ _
            0 if self.raw => return Some((1, Some(Press { ctrl: true, ..plain(Key::Ctrl(' ')) }))),
            0x1C..=0x1F if self.raw => return Some((1, Some(Press { ctrl: true, ..plain(Key::Ctrl((first + 0x40) as char)) }))),
            0..0x20 => return Some((1, None)),
            _ => return Self::letter(&self.begun),
        };
        Some((1, Some(plain(key))))
    }

    fn letter(bytes: &[u8]) -> Option<(usize, Option<Press>)> {
        match core::str::from_utf8(bytes) {
            Ok(text) => text.chars().next().map(|c| (c.len_utf8(), (!c.is_control()).then_some(plain(Key::Char(c))))),
            Err(e) => e.error_len().map(|n| (n, None)),
        }
    }

    fn sequence(&self) -> Option<(usize, Option<Press>)> {
        let all = &self.begun;
        let longest = if self.asks { LONGEST_ANSWER } else { LONGEST };
        match *all.get(1)? {
            // Words of any length, up to ESC \ or a bell.
            b'P' | b'_' | b']' if self.asks => {
                let is_whole = all.ends_with(b"\x1b\\") && all.len() > 3 || all.ends_with(b"\x07");
                return (is_whole || all.len() > longest).then_some((all.len(), None));
            }
            b'[' | b'O' => (),
            b' '..=0x7E | 0x80.. if self.raw => {
                let (used, press) = Self::letter(&all[1..])?;
                let alt = |p: Press| if let Key::Char(c) = p.key { Press { key: Key::Alt(c), alt: true, ..p } } else { p };
                return Some((used + 1, press.map(alt)));
            }
            // Alt and a letter.
            b'b' => return Some((2, Some(plain(Key::Left { word: true })))),
            b'f' => return Some((2, Some(plain(Key::Right { word: true })))),
            0x7F => return Some((2, Some(plain(Key::Backspace { word: true })))),
            // Escape, and then something else.
            _ => return Some((1, Some(plain(Key::Escape)))),
        }
        let Some(end) = all[2..].iter().position(|b| (0x40..=0x7E).contains(b)).map(|i| i + 2) else {
            return (all.len() > longest).then_some((all.len(), None));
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
        let (shift, alt, ctrl) = (held & 1 != 0, held & 2 != 0, held & 4 != 0);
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
            (b'~', 2) if self.raw => Key::Insert,
            (b'Q', _) | (b'~', 12) => Key::F(2),
            (c @ b'P'..=b'S', _) if self.raw => Key::F(c - b'O'),
            // There are gaps in it.
            (b'~', n @ (11..=15 | 17..=21 | 23..=24)) if self.raw => Key::F((n - 10 - u32::from(n > 16) - u32::from(n > 22)) as u8),
            _ => return Some((end + 1, None)),
        };
        Some((end + 1, Some(Press { key, shift, ctrl, alt })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn presses(came: Vec<Came>) -> Vec<Press> {
        came.into_iter().map(|c| if let Came::Press(p) = c { p } else { panic!("{c:?}") }).collect()
    }

    fn keys(bytes: &[u8]) -> Vec<Key> {
        let whole = Decoder::default().feed(bytes, 0);
        // In pieces it is the same.
        let mut d = Decoder::default();
        let pieces: Vec<Came> = bytes.iter().flat_map(|b| d.feed(&[*b], 0)).collect();
        assert_eq!(whole, pieces);
        presses(whole).into_iter().map(|p| p.key).collect()
    }

    #[test]
    fn what_is_pasted() {
        let whole = || Decoder { whole: true, ..Decoder::default() };
        let press = |c| Came::Press(plain(Key::Char(c)));
        let bytes = "a\x1b[200~if x\r\tü\r\n\n\x1b[31m\x03\0\x1b[201~b".as_bytes();
        let all = [press('a'), Came::Paste("if x\n\tü\n\n[31m".into()), press('b')];
        assert_eq!(whole().feed(bytes, 0), all);
        let mut d = whole();
        assert_eq!(bytes.iter().flat_map(|b| d.feed(&[*b], 0)).collect::<Vec<_>>(), all);
        // Who wants only keys gets them, without what is around them.
        assert_eq!(keys(b"\x1b[200~a\rb\x1b[201~c"), [Key::Char('a'), Key::Enter, Key::Char('b'), Key::Char('c')]);
        // It begins for one who wants it whole, and stays so.
        let mut d = whole();
        assert!(d.feed(b"\x1b[200~x\r", 0).is_empty());
        d.whole = false;
        assert_eq!(d.feed(b"y\x1b[201~z", 0), [Came::Paste("x\ny".into()), press('z')]);
        // Without an end, and an end without a beginning.
        let mut d = whole();
        assert!(d.feed(b"\x1b[200~x\x1b", 10).is_empty() && d.time(1_000_000).is_none());
        assert_eq!((d.time(6_000_000), d.time(7_000_000)), (Some(Came::Paste("x".into())), None));
        assert_eq!(d.feed(b"\x1b[201~q", 0), [press('q')]);
        // Far too much: not all of it is kept, but enough to know that it was.
        let mut d = whole();
        d.feed(PASTE, 0);
        d.feed(&vec![b'x'; MOST_PASTED * 2], 0);
        let [Came::Paste(text)] = &d.feed(PASTED, 0)[..] else { panic!() };
        assert!(text.len() > MOST_PASTED && text.len() < MOST_PASTED + 100);
    }

    #[test]
    fn keys_of_a_terminal() {
        assert_eq!(keys("aü€".as_bytes()), [Key::Char('a'), Key::Char('ü'), Key::Char('€')]);
        assert_eq!(keys(b"\r\r\n\n\t\x7f\x08\x03"), [Key::Enter, Key::Enter, Key::Enter, Key::Tab { back: false }, Key::Backspace { word: false }, Key::Backspace { word: true }, Key::Ctrl('c')]);
        assert_eq!(keys(b"\x1b[A\x1bOB\x1b[1;5C\x1b[D\x1b[H\x1b[4~\x1b[3~\x1b[5~\x1b[6~\x1b[Z"), [
            Key::Up { shift: false }, Key::Down { shift: false }, Key::Right { word: true }, Key::Left { word: false }, Key::Home, Key::End, Key::Delete { word: false }, Key::PageUp, Key::PageDown,
            Key::Tab { back: true }
        ]);
        assert_eq!(keys(b"\x1bOQ\x1b[12~"), [Key::F(2), Key::F(2)]);
        // Unknown ones, damaged letters and answers of the terminal say nothing.
        assert_eq!(keys(b"\x1b[24~\x1b[?1;2c\xffx\xc3(y\x00"), [Key::Char('x'), Key::Char('('), Key::Char('y')]);
        assert_eq!(keys(&[b"\x1b[".as_slice(), &[b'1'; 100], b"xz"].concat()).last(), Some(&Key::Char('z')));
        assert_eq!(Decoder::default().feed(b"\x1b[1;2A", 0), [Came::Press(Press { key: Key::Up { shift: true }, shift: true, ctrl: false, alt: false })]);
    }

    #[test]
    fn all_keys_for_another_computer() {
        let raw = |bytes: &[u8]| {
            let mut d = Decoder { raw: true, ..Decoder::default() };
            presses(bytes.iter().flat_map(|b| d.feed(&[*b], 0)).collect())
        };
        let all = |bytes| raw(bytes).into_iter().map(|p| p.key).collect::<Vec<_>>();
        assert_eq!(all(b"\x1bOP\x1bOS\x1b[15~\x1b[17~\x1b[20~\x1b[21~\x1b[23~\x1b[24~"), [1, 4, 5, 6, 9, 10, 11, 12].map(Key::F));
        assert_eq!(all(b"\x1b[2~\x08\x1c\x1d\x1e\x1f\0"), [Key::Insert, Key::Ctrl('h'), Key::Ctrl('\\'), Key::Ctrl(']'), Key::Ctrl('^'), Key::Ctrl('_'), Key::Ctrl(' ')]);
        assert_eq!(all("\x1bb\x1bü\x1b\x1b[A\r".as_bytes()), [Key::Alt('b'), Key::Alt('ü'), Key::Escape, Key::Up { shift: false }, Key::Enter]);
        assert_eq!(raw(b"\x1b[1;6P\x1b[1;3C"), [Press { shift: true, ctrl: true, ..plain(Key::F(1)) }, Press { alt: true, ..plain(Key::Right { word: true }) }]);
    }

    #[test]
    fn answers_are_no_keys() {
        let all = b"a\x1bP>|kitty(0.46.0)\x1b\\b\x1bP1$r0;48:2:1:2:3m\x1b\\\x1b[?2026;2$y\x1b_Gi=31;OK\x1b\\\x1b[A\x1b[?65;1;2;4;6;9;15;16;17;18;21;22;28;29cx";
        for piece in [1, 3, 1000] {
            let mut d = Decoder { asks: true, ..Decoder::default() };
            let typed = presses(all.chunks(piece).flat_map(|b| d.feed(b, 0)).collect());
            assert_eq!(typed, [Key::Char('a'), Key::Char('b'), Key::Up { shift: false }, Key::Char('x')].map(plain));
            let answers = d.stop_asking();
            assert!(answers.len() == 5 && answers[0].ends_with(b"0)\x1b\\") && crate::ask::is_last(&answers[4]), "{answers:?}");
            assert!(crate::ask::read("xterm-kitty", &answers).is_some_and(|p| p.pictures && p.together));
        }
        // One that never ends, and far too many.
        let mut d = Decoder { asks: true, ..Decoder::default() };
        assert!(d.feed(&[b"\x1bP".as_slice(), &[b'1'; 200]].concat(), 0).is_empty());
        assert!(d.stop_asking().is_empty() && presses(d.feed(b"k", 0)) == [plain(Key::Char('k'))]);
        d.asks = true;
        d.feed(&b"\x1b[?1c".repeat(100), 0);
        assert_eq!(d.stop_asking().len(), MOST_ANSWERS);
        // Nobody asked.
        assert_eq!(presses(Decoder::default().feed(b"\x1bPx", 0)), [plain(Key::Escape), plain(Key::Char('P')), plain(Key::Char('x'))]);
    }

    #[test]
    fn escape_alone() {
        let mut d = Decoder::default();
        assert!(d.feed(b"\x1b", 10).is_empty() && d.time(20).is_none());
        assert_eq!((d.time(60_000), d.time(200_000)), (Some(Came::Press(plain(Key::Escape))), None));
        assert_eq!(presses(d.feed(b"\x1bx", 0)), [plain(Key::Escape), plain(Key::Char('x'))]);
    }
}
