//! Bytes of strangers as letters that can be shown.

use alloc::{string::String, vec::Vec};

/// Of Windows, 0x80 on, which most of those who say Latin 1 mean.
const WINDOWS: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8D}Ž\u{8F}\u{90}‘’“”•–—˜™š›œ\u{9D}žŸ";

pub(crate) fn latin(b: u8) -> char {
    match b {
        0x80..=0x9F => WINDOWS.chars().nth(b as usize - 0x80).unwrap_or('?'),
        b => b as char,
    }
}

/// UTF-8, or else what it was before that.
pub fn decode(bytes: &[u8]) -> String {
    core::str::from_utf8(bytes).map_or_else(|_| bytes.iter().map(|b| latin(*b)).collect(), String::from)
}

/// Nothing that isn't seen, or that turns the line around.
fn is_seen(c: char) -> bool {
    !c.is_control() && !matches!(c as u32, 0x00AD | 0x061C | 0x115F..=0x1160 | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F | 0xFE00..=0xFE0F | 0xFEFF | 0xFFF0..=0xFFFB | 0xE0000..=0xE0FFF)
}

/// A line for the screen: tabs become spaces, sequences for terminals and whatever can't be seen go away.
pub fn clean(text: &str) -> String {
    let (mut out, mut at, mut rest) = (String::with_capacity(text.len()), 0, text.chars());
    while let Some(c) = rest.next() {
        match c {
            '\t' => {
                let n = 8 - at % 8;
                (0..n).for_each(|_| out.push(' '));
                at += n;
            }
            '\x1b' | '\u{9b}' => {
                if c == '\x1b' {
                    let kind = rest.as_str();
                    if !kind.starts_with('[') {
                        // Others have one letter more, and titles go on to a bell.
                        if rest.next() == Some(']') {
                            rest.by_ref().find(|c| matches!(c, '\x07' | '\x1b' | '\u{9c}'));
                        }
                        continue;
                    }
                    rest.next();
                }
                rest.by_ref().find(|c| !matches!(c, ' '..='?'));
            }
            c if is_seen(c) => {
                out.push(c);
                at += 1;
            }
            _ => (),
        }
    }
    out
}

/// Both, for a line that is shown.
pub fn line(bytes: &[u8]) -> String {
    clean(&decode(bytes))
}

/// Only what one side may say to the other in one line.
pub(crate) fn is_one_line(text: &str) -> bool {
    !text.contains(['\r', '\n', '\0'])
}

/// Letters of `text`, at most so many.
pub fn short(text: &str, most: usize) -> &str {
    text.char_indices().nth(most).map_or(text, |(i, _)| &text[..i])
}

pub(crate) fn number(bytes: &[u8]) -> Option<u64> {
    core::str::from_utf8(bytes).ok().filter(|t| t.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()
}

/// The words of a line, any number of spaces between them.
pub(crate) fn words(line: &[u8]) -> Vec<&[u8]> {
    line.split(u8::is_ascii_whitespace).filter(|w| !w.is_empty()).collect()
}

#[test]
fn what_is_shown() {
    for (raw, shown) in [
        (&b"a\tb"[..], "a       b"), (b"\x1b[1;31mred\x1b[0m!", "red!"), (b"\x1b]0;title\x07x\x1bcy", "xy"), (b"\x9b31mx", "›31mx"), (b"a\x00\x07\x08\rb", "ab"), (b"Gr\xfc\xdfe \x80 5", "Grüße € 5"),
        ("ab\u{202e}c\u{200b}\u{9b}2Jd".as_bytes(), "abcd"), (b"\x1b[", ""), (b"\x1b", ""), (b"\x1b]never", ""),
    ] {
        assert_eq!(line(raw), shown);
    }
    assert_eq!((short("äöü", 2), short("a", 2), number(b"+5"), number(b"17"), words(b"  a  b ").len()), ("äö", "a", None, Some(17), 2));
}
