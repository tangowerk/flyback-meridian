//! The film's data as an app gets it (tools/scene/film/app.py): in pieces, each packed by itself, in the order in which the film needs them. They are read one after the
//! other, and unpacked to where they belong, while the first scenes already play.

use alloc::vec::Vec;
use core::ops::Range;
use miniz_oxide::inflate::decompress_slice_iter_to_slice;

const MAGIC: &[u8; 8] = b"LBPIECES";
/// Bytes before the table, and of each piece in it.
pub const HEAD: usize = 24;
const ENTRY: usize = 20;
/// Bytes of a piece at most, unpacked.
pub const PIECE: usize = 256 << 10;
const MOST: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    to: usize,
    size: usize,
    from: usize,
    packed: usize,
    sum: u32,
}

/// What is there and what isn't.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pieces {
    pieces: Vec<Piece>,
    /// The first ones, without which it can't begin.
    early: usize,
    /// Bytes when all is unpacked.
    pub size: usize,
    done: usize,
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

/// CRC-32 as in zip files.
fn sum(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < 256 {
            let (mut n, mut bit) = (i as u32, 0);
            while bit < 8 {
                n = n >> 1 ^ if n & 1 == 1 { 0xEDB8_8320 } else { 0 };
                bit += 1;
            }
            table[i] = n;
            i += 1;
        }
        table
    };
    !bytes.iter().fold(!0, |n, b| n >> 8 ^ TABLE[(n as u8 ^ b) as usize])
}

impl Pieces {
    /// How many bytes from the start of the file `read` needs, by its first [`HEAD`].
    pub fn table(head: &[u8]) -> Option<usize> {
        let count = word(head, 12)? as usize;
        (head.starts_with(MAGIC) && (1..=MOST).contains(&count)).then_some(HEAD + count * ENTRY)
    }

    /// `room`: bytes there are for all that comes out.
    pub fn read(start: &[u8], room: usize) -> Option<Self> {
        let table = start.get(HEAD..Self::table(start)?)?;
        let (size, early) = (word(start, 8)? as usize, word(start, 16)? as usize);
        let pieces: Vec<_> = table.as_chunks::<ENTRY>().0.iter().map(|entry| {
            let [to, size, from, packed, sum] = [0, 4, 8, 12, 16].map(|at| word(entry, at).unwrap_or(0));
            Piece { to: to as usize, size: size as usize, from: from as usize + HEAD + table.len(), packed: packed as usize, sum }
        }).collect();
        // Without gaps in the file: it is read in one go.
        let mut next = HEAD + table.len();
        let good = pieces.iter().all(|p| {
            let follows = p.from == next && p.packed <= PIECE + PIECE / 8;
            next += p.packed;
            follows && p.size <= PIECE && p.to.checked_add(p.size).is_some_and(|end| end <= size)
        });
        (good && size <= room && early <= pieces.len()).then_some(Self { pieces, early, size, done: 0 })
    }

    /// Where in the file the next piece lies, and how many bytes; `None`: all are there.
    pub fn next(&self) -> Option<(usize, usize)> {
        self.pieces.get(self.done).map(|p| (p.from, p.packed))
    }

    /// Bytes of the file that are of use.
    pub fn end(&self) -> usize {
        self.pieces.last().map_or(0, |p| p.from + p.packed)
    }

    /// Its place when unpacked.
    pub fn place(&self) -> Option<Range<usize>> {
        self.pieces.get(self.done).map(|p| p.to..p.to + p.size)
    }

    /// Unpacks the next piece to its place. `None`: it is damaged.
    pub fn take(&mut self, packed: &[u8], to: &mut [u8]) -> Option<()> {
        let piece = *self.pieces.get(self.done).filter(|p| p.size == to.len())?;
        let len = decompress_slice_iter_to_slice(to, core::iter::once(packed), false, true).ok()?;
        (len == piece.size && sum(to) == piece.sum).then(|| self.done += 1)
    }

    /// It can begin.
    pub fn can_begin(&self) -> bool {
        self.done >= self.early
    }

    /// So much of the whole is there.
    pub fn has(&self, part: &Range<usize>) -> bool {
        !self.pieces[self.done..].iter().any(|p| p.to < part.end && part.start < p.to + p.size)
    }

    pub fn is_whole(&self) -> bool {
        self.done == self.pieces.len()
    }

    /// How many of how many are there; of those it needs to begin, as long as it can't.
    pub fn so_far(&self) -> (usize, usize) {
        if self.can_begin() { (self.done, self.pieces.len()) } else { (self.done, self.early) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// Two pieces, stored as they are.
    fn file() -> Vec<u8> {
        let stored = |bytes: &[u8]| {
            let len = bytes.len() as u16;
            let mut out = vec![1];
            out.extend(len.to_le_bytes());
            out.extend((!len).to_le_bytes());
            out.extend(bytes);
            out
        };
        let (a, b) = (stored(b"world"), stored(b"hello "));
        let mut out = MAGIC.to_vec();
        for n in [11, 2, 1, 0, 6, 5, 0, a.len() as u32, sum(b"world"), 0, 6, a.len() as u32, b.len() as u32, sum(b"hello ")] {
            out.extend(n.to_le_bytes());
        }
        out.extend(a);
        out.extend(b);
        out
    }

    #[test]
    fn comes_out_in_pieces() {
        assert_eq!(sum(b"123456789"), 0xCBF4_3926);
        let file = file();
        let mut pieces = Pieces::read(&file, 11).unwrap();
        let mut all = [0; 11];
        let mut steps = Vec::new();
        while let Some((at, len)) = pieces.next() {
            let place = pieces.place().unwrap();
            assert!(!pieces.has(&place) && (!pieces.can_begin() || pieces.has(&(6..11))));
            pieces.take(&file[at..at + len], &mut all[place]).unwrap();
            steps.push((pieces.can_begin(), pieces.is_whole(), pieces.so_far()));
        }
        assert_eq!(&all, b"hello world");
        assert_eq!(steps, [(true, false, (1, 2)), (true, true, (2, 2))]);
    }

    #[test]
    fn damaged_files_are_refused() {
        let good = file();
        assert!(Pieces::read(&good, 10).is_none(), "no room");
        assert!(Pieces::read(&good[..60], 11).is_none(), "cut off in the table");
        // Whatever is wrong with a number: refused at once, or when the piece comes, but nothing worse.
        for at in 0..good.len() {
            for bit in 0..8 {
                let mut bad = good.clone();
                bad[at] ^= 1 << bit;
                let Some(mut pieces) = Pieces::read(&bad, 11) else { continue };
                let mut all = [0; 11];
                while let Some((from, len)) = pieces.next() {
                    if bad.get(from..from + len).zip(pieces.place()).and_then(|(p, place)| pieces.take(p, &mut all[place])).is_none() {
                        break;
                    }
                }
            }
        }
    }

    /// Textures that pictures of the ship in space read, and the lettering; tools/scene/film/app.py has the same list.
    #[test]
    fn space_only_reads_what_comes_early() {
        use crate::film::{Name, Texture::*};
        let early = [Words, Noise, Waves, Around, Table, Towns, ShipColour, ShipBump, ShipStuff, ShipGlow];
        let made = [NearShadow, FarShadow, Mirrored, Scene, Soft, Bloom, Streaks];
        for name in [Name::Planet, Name::Ship, Name::Cast, Name::Star, Name::Puff, Name::Letter] {
            for (texture, _) in name.program().reads() {
                assert!(early.contains(&texture) || made.contains(&texture), "{name:?} reads {texture:?}");
            }
        }
    }

    /// With the real file, if it has been made here: as `pack.py` made it.
    #[test]
    fn the_real_file_comes_out() {
        let at = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/scene/film");
        let (Ok(packed), Ok(film)) = (std::fs::read(std::format!("{at}.pieces")), std::fs::read(std::format!("{at}.bin"))) else { return };
        let mut pieces = Pieces::read(&packed, 88 << 20).unwrap();
        let mut all = vec![0; pieces.size];
        let mut begins = 0;
        while let Some((from, len)) = pieces.next() {
            let place = pieces.place().unwrap();
            pieces.take(&packed[from..from + len], &mut all[place]).unwrap();
            begins += usize::from(!pieces.can_begin());
        }
        assert!(all == film && begins < pieces.so_far().1 / 2, "{begins}");
    }
}
