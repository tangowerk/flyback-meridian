//! Folders and the chains of clusters behind them: for whoever has to see all of a volume, and not one file.

use crate::{Medium, Res, exfat, fat, long, quad, read, short, volume::Shape};
use alloc::{string::String, vec::Vec};
use core::cell::RefCell;

/// Blocks of a table that are kept in one piece, and how many pieces.
const PIECE: u32 = 64;
const KEPT: usize = 16;

/// One chain's end, whatever the table calls it.
pub const END: u32 = u32::MAX;
/// What a chain never goes on with: free, bad, or behind the last one.
pub const BROKEN: u32 = 0;

/// The table of a volume, read where it is wanted.
pub struct Chains<'a, M> {
    pub m: &'a M,
    pub shape: &'a Shape,
    pub from: u64,
    pieces: RefCell<Vec<(u32, Vec<u8>)>>,
}

impl<'a, M: Medium> Chains<'a, M> {
    pub fn new(m: &'a M, shape: &'a Shape, from: u64) -> Self {
        Self { m, shape, from, pieces: RefCell::default() }
    }

    /// As it stands there, but for the two that all kinds have.
    pub async fn next(&self, cluster: u32) -> Res<u32> {
        let (table, len, bits) = match self.shape {
            Shape::Fat(f) => (f.reserved, f.table_len, f.bits as u32),
            Shape::Exfat(x) => (x.table, x.table_len, 32),
        };
        // With 12 bits all of it is less than one piece.
        let (piece, at) = if bits == 12 { (0, cluster as usize * 3 / 2) } else { (cluster / (PIECE * 4096 / bits), cluster as usize % (PIECE * 4096 / bits) as usize * bits as usize / 8) };
        let has = self.pieces.borrow().iter().position(|p| p.0 == piece);
        match has {
            // The one that was used last is at the end.
            Some(i) => {
                let pieces = &mut *self.pieces.borrow_mut();
                let one = pieces.remove(i);
                pieces.push(one);
            }
            None => {
                let bytes = read(self.m, self.from + (table + piece * PIECE) as u64, len.saturating_sub(piece * PIECE).min(PIECE) as u64).await?;
                let pieces = &mut *self.pieces.borrow_mut();
                if pieces.len() == KEPT {
                    pieces.remove(0);
                }
                pieces.push((piece, bytes));
            }
        }
        let pieces = self.pieces.borrow();
        let Some((_, bytes)) = pieces.last() else { return Ok(BROKEN) };
        let (entry, end, bad) = match (self.shape, bits) {
            (Shape::Exfat(_), _) => (long(bytes, at), exfat::END, u32::MAX - 8),
            (_, 12) => (short(bytes, at) >> (cluster % 2 * 4) & 0xFFF, 0xFF8, 0xFF7),
            (_, 16) => (short(bytes, at), 0xFFF8, 0xFFF7),
            _ => (long(bytes, at) & 0x0FFF_FFFF, 0x0FFF_FFF8, fat::BAD),
        };
        Ok(match entry {
            e if e >= end => END,
            e if e >= bad || !self.shape.is_inside(e) => BROKEN,
            e => e,
        })
    }
}

/// Something in a folder that has clusters, or could have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub is_folder: bool,
    /// 0: none.
    pub first: u32,
    pub size: u64,
    /// Its clusters follow each other, and the table says nothing of them.
    pub straight: bool,
    /// Where it stands in its folder: the first of its entries, and how many; and where its first cluster is said.
    pub at: usize,
    pub entries: usize,
    /// Neither `.` nor `..`, nor what belongs to the volume.
    pub counts: bool,
    /// exFAT's map of what is used.
    pub is_map: bool,
}

/// All that is in a folder.
pub fn items(shape: &Shape, folder: &[u8]) -> Vec<Item> {
    match shape {
        Shape::Fat(f) => of_fat(f.bits == 32, folder),
        Shape::Exfat(_) => of_exfat(folder),
    }
}

fn of_fat(is_32: bool, folder: &[u8]) -> Vec<Item> {
    let (mut all, mut long_name): (Vec<Item>, Vec<u16>) = (Vec::new(), Vec::new());
    for (i, e) in folder.as_chunks::<32>().0.iter().enumerate() {
        match (e[0], e[11] & 0x3F) {
            (0, _) => break,
            (0xE5, _) => long_name.clear(),
            (n, 0x0F) => {
                // They come from the last piece to the first one.
                if n & 0x40 != 0 {
                    long_name.clear();
                }
                let letters = [&e[1..11], &e[14..26], &e[28..32]].concat();
                let mut piece: Vec<u16> = letters.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| !matches!(c, 0 | 0xFFFF)).collect();
                piece.append(&mut long_name);
                long_name = piece;
            }
            (_, kind) if kind & 0x08 != 0 => long_name.clear(),
            (first, kind) => {
                let part = |b: &[u8]| -> String { b.iter().map(|b| if b.is_ascii_graphic() { *b as char } else if *b == b' ' { ' ' } else { '?' }).collect::<String>().trim_end().into() };
                // Windows notes there that a short name is one in small letters.
                let low = |name: String, bit: u8| if e[12] & bit != 0 { name.to_ascii_lowercase() } else { name };
                let (stem, ending) = (low(part(&e[..8]), 8), low(part(&e[8..11]), 16));
                let name = match &long_name[..] {
                    [] if ending.is_empty() => stem,
                    [] => alloc::format!("{stem}.{ending}"),
                    some => crate::words(char::decode_utf16(some.iter().copied()).map(|c| c.unwrap_or('\u{FFFD}'))),
                };
                long_name.clear();
                let high = if is_32 { short(e, 20) << 16 } else { 0 };
                all.push(Item { name, is_folder: kind & 0x10 != 0, first: high | short(e, 26), size: long(e, 28) as u64, straight: false, at: i * 32, entries: 1, counts: first != b'.', is_map: false });
            }
        }
    }
    all
}

fn of_exfat(folder: &[u8]) -> Vec<Item> {
    let entries = folder.as_chunks::<32>().0;
    let (mut all, mut i) = (Vec::new(), 0);
    while let Some(e) = entries.get(i).filter(|e| e[0] != 0) {
        let n = match e[0] {
            0x85 => 1 + e[1] as usize,
            // Its map and its table for capital letters.
            0x81 | 0x82 => {
                all.push(Item { name: if e[0] == 0x81 { "the map of what is used" } else { "the table of capital letters" }.into(), is_folder: false, first: long(e, 20), size: quad(e, 24), straight: false, at: i * 32, entries: 1, counts: false, is_map: e[0] == 0x81 });
                1
            }
            _ => 1,
        };
        if let Some(set) = entries.get(i..i + n).filter(|s| n >= 3 && s[1][0] == 0xC0) {
            let letters = set[2..].iter().filter(|e| e[0] == 0xC1).flat_map(|e| e[2..].as_chunks::<2>().0).map(|c| u16::from_le_bytes(*c)).take(set[1][3] as usize);
            let name = crate::words(char::decode_utf16(letters).map(|c| c.unwrap_or('\u{FFFD}')));
            all.push(Item { name, is_folder: e[4] & 0x10 != 0, first: long(&set[1], 20), size: quad(&set[1], 24), straight: set[1][1] & 2 != 0, at: i * 32, entries: n, counts: true, is_map: false });
            i += n;
        } else {
            i += 1;
        }
    }
    all
}
