//! Pictures by kitty's graphics protocol (<https://sw.kovidgoyal.net/kitty/graphics-protocol/>). The dots go to the terminal once; then a letter that is no
//! letter stands wherever a part of the picture is to be seen, so it scrolls, hides and goes as the text around it does.

use crate::keys;
use alloc::{format, string::String, sync::Arc, vec::Vec};
use core::fmt::Write;
use flyback_home::Photo;

/// Where it stands the terminal shows a part of a picture: which one says the colour of the letter, which row a mark on it, and the column is counted.
pub const PLACE: char = '\u{10EEEE}';
/// The marks for the rows 0, 1, 2 and so on, as kitty has them.
const MARKS: [u16; 64] = [
    0x305, 0x30D, 0x30E, 0x310, 0x312, 0x33D, 0x33E, 0x33F, 0x346, 0x34A, 0x34B, 0x34C, 0x350, 0x351, 0x352, 0x357, 0x35B, 0x363, 0x364, 0x365, 0x366, 0x367, 0x368, 0x369, 0x36A, 0x36B, 0x36C, 0x36D, 0x36E, 0x36F, 0x483,
    0x484, 0x485, 0x486, 0x487, 0x592, 0x593, 0x594, 0x595, 0x597, 0x598, 0x599, 0x59C, 0x59D, 0x59E, 0x59F, 0x5A0, 0x5A1, 0x5A8, 0x5A9, 0x5AB, 0x5AC, 0x5AF, 0x5C4, 0x610, 0x611, 0x612, 0x613, 0x614, 0x615, 0x616, 0x617,
    0x657, 0x658,
];
/// The terminal keeps so many of ours.
const MOST: usize = 4;
/// Dots in one order, as bytes: 4096 letters, the most there may be. And how many orders go at once.
const PIECE: usize = 3072;
const PIECES: usize = 4;
/// Other programs count theirs from 1 on.
const FIRST: u32 = 0x46_4D_01;

/// The mark for a row.
pub fn mark(row: u32) -> char {
    MARKS.get(row as usize).and_then(|m| char::from_u32(*m as u32)).unwrap_or('\u{305}')
}

struct Sent {
    photo: Arc<Photo>,
    rows: usize,
    id: u32,
    /// Bytes that are on their way.
    at: usize,
    there: bool,
}

#[derive(Default)]
pub struct Pictures {
    all: Vec<Sent>,
    /// So many there were.
    count: u32,
}

impl Pictures {
    /// These are in sight. What the terminal is told to forget for them.
    pub fn want(&mut self, photos: &[(Arc<Photo>, usize)]) -> String {
        let mut out = String::new();
        for (photo, rows) in photos.iter().rev().take(MOST) {
            let is_whole = photo.width > 0 && photo.height > 0 && photo.dots.len() == photo.width * photo.height * 3;
            if !is_whole || *rows == 0 || *rows > MARKS.len() || self.all.iter().any(|s| Arc::ptr_eq(&s.photo, photo)) {
                continue;
            }
            if self.all.len() >= MOST {
                // Never one that is half on its way: its order has no end yet.
                let Some(old) = self.all.iter().position(|s| (s.there || s.at == 0) && !photos.iter().any(|p| Arc::ptr_eq(&p.0, &s.photo))) else { continue };
                forget(&self.all.remove(old), &mut out);
            }
            self.all.push(Sent { photo: photo.clone(), rows: *rows, id: FIRST + self.count % 0xFF, at: 0, there: false });
            self.count += 1;
        }
        out
    }

    /// Its number, once all of it is there.
    pub fn number(&self, photo: &Arc<Photo>) -> Option<u32> {
        self.all.iter().find(|s| s.there && Arc::ptr_eq(&s.photo, photo)).map(|s| s.id)
    }

    /// The next dots for the terminal, and whether a picture is whole with them.
    pub fn more(&mut self) -> Option<(String, bool)> {
        let s = self.all.iter_mut().find(|s| !s.there)?;
        let mut out = String::new();
        for _ in 0..PIECES {
            let piece = &s.photo.dots[s.at..(s.at + PIECE).min(s.photo.dots.len())];
            let goes_on = s.at + piece.len() < s.photo.dots.len();
            out += "\x1b_G";
            if s.at == 0 {
                let _ = write!(out, "a=t,f=24,t=d,i={},s={},v={},", s.id, s.photo.width, s.photo.height);
            }
            let _ = write!(out, "q=2,m={};{}\x1b\\", goes_on as u8, keys::base64(piece));
            s.at += piece.len();
            if !goes_on {
                let _ = write!(out, "\x1b_Ga=p,U=1,i={},c={},r={},q=2\x1b\\", s.id, s.photo.columns, s.rows);
                s.there = true;
                break;
            }
        }
        Some((out, s.there))
    }

    /// Nothing of ours stays in the terminal.
    pub fn leave(&mut self) -> String {
        let mut out = String::new();
        for s in self.all.drain(..) {
            if s.at > 0 && !s.there {
                // The order that has begun ends here; what has come isn't a picture, and the terminal drops it.
                out += "\x1b_Gq=2,m=0;\x1b\\";
            }
            forget(&s, &mut out);
        }
        out
    }
}

fn forget(s: &Sent, out: &mut String) {
    if s.at > 0 {
        *out += &format!("\x1b_Ga=d,d=I,i={},q=2\x1b\\", s.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn photo(width: usize, height: usize) -> Arc<Photo> {
        Arc::new(Photo { left: 0, columns: 10, width, height, dots: vec![7; width * height * 3], halves: Vec::new() })
    }

    #[test]
    fn a_picture_goes_in_pieces() {
        let mut p = Pictures::default();
        let big = photo(100, 100);
        assert_eq!(p.want(&[(big.clone(), 5)]), "");
        assert_eq!(p.want(&[(big.clone(), 5)]), "");
        let (mut all, mut times) = (String::new(), 0);
        loop {
            assert!(p.number(&big).is_none());
            let (out, whole) = p.more().unwrap();
            (all, times) = (all + &out, times + 1);
            if whole {
                break;
            }
        }
        assert!(times == 3 && p.more().is_none() && p.number(&big) == Some(FIRST));
        let orders: Vec<&str> = all.split("\x1b\\").filter(|o| !o.is_empty()).collect();
        assert!(orders[0].starts_with("\x1b_Ga=t,f=24,t=d,i=4607233,s=100,v=100,q=2,m=1;"), "{}", &orders[0][..60]);
        assert!(orders[1..9].iter().all(|o| o.starts_with("\x1b_Gq=2,m=1;") && o.len() == 11 + 4096));
        assert!(orders[9].starts_with("\x1b_Gq=2,m=0;") && orders[10] == "\x1b_Ga=p,U=1,i=4607233,c=10,r=5,q=2" && orders.len() == 11, "{orders:?}");
    }

    #[test]
    fn old_ones_go() {
        let mut p = Pictures::default();
        let all: Vec<_> = (0..6).map(|_| (photo(2, 2), 1)).collect();
        p.want(&all[..4]);
        while p.more().is_some() {}
        // Those that are in sight stay.
        let out = p.want(&all[3..5]);
        assert!(out.matches("a=d,d=I").count() == 1 && p.number(&all[3].0).is_some() && p.number(&all[4].0).is_none(), "{out:?}");
        assert_eq!(p.leave().matches("a=d,d=I").count(), 3);
        assert!(p.more().is_none());
        // One that was half there.
        p.want(&[(photo(200, 200), 3)]);
        p.more();
        assert!(p.leave().starts_with("\x1b_Gq=2,m=0;\x1b\\\x1b_Ga=d"));
        // Nonsense isn't sent.
        p.want(&[(photo(0, 5), 3), (photo(1, 1), 0), (photo(1, 1), 65)]);
        assert!(p.more().is_none());
    }
}
