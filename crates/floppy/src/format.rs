//! Kinds of disks whose sectors are known, and what was found of them.

use crate::flux::{Bits, Reading, Turn};
use crate::{gcr, mfm};
use alloc::{string::String, vec, vec::Vec};
use core::ops::Range;

/// How sectors become cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    /// MFM as the controllers of PCs, the Atari ST and many others write it.
    Ibm,
    /// MFM, a whole track at a time.
    Amiga,
    /// GCR as in the drives of Commodore.
    Commodore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub name: &'static str,
    pub code: Code,
    pub cylinders: u8,
    pub heads: u8,
    /// In a track. Commodore's outer ones have more, see `sectors`.
    pub sectors: u8,
    pub size: u16,
    /// In one turn. Commodore's: see `cells`.
    pub cells: u32,
    /// 48 tracks in an inch: a drive for 96 makes two steps for each.
    pub wide: bool,
    /// Only 5.25".
    pub large: bool,
    /// For disks and drives with high density.
    pub dense: bool,
}

const fn pc(name: &'static str, cylinders: u8, heads: u8, sectors: u8) -> Format {
    Format { name, code: Code::Ibm, cylinders, heads, sectors, size: 512, cells: 100_000, wide: cylinders == 40, large: cylinders == 40, dense: false }
}

pub const PC_1200: Format = Format { cells: 166_666, large: true, dense: true, ..pc("PC 1.2 MB", 80, 2, 15) };
pub const PC_1440: Format = Format { cells: 200_000, dense: true, ..pc("PC 1.44 MB", 80, 2, 18) };
pub const AMIGA: Format = Format { code: Code::Amiga, ..pc("Amiga 880 KB", 80, 2, 11) };
pub const AMIGA_HD: Format = Format { code: Code::Amiga, cells: 200_000, dense: true, ..pc("Amiga 1.76 MB", 80, 2, 22) };
pub const C1541: Format = Format { name: "Commodore 1541", code: Code::Commodore, cylinders: 35, heads: 1, sectors: 21, size: 256, cells: 0, wide: true, large: true, dense: false };
pub const C1541_40: Format = Format { name: "Commodore 1541, 40 tracks", cylinders: 40, ..C1541 };

pub const FORMATS: [Format; 11] = [
    pc("PC 160 KB", 40, 1, 8), pc("PC 180 KB", 40, 1, 9), pc("PC 320 KB", 40, 2, 8), pc("PC 360 KB", 40, 2, 9), pc("PC 720 KB", 80, 2, 9), PC_1200, PC_1440,
    AMIGA, AMIGA_HD, C1541, C1541_40,
];

impl Format {
    /// How it is typed: `880k`.
    pub fn word(&self) -> String {
        alloc::format!("{}k", self.bytes() >> 10)
    }

    pub fn of_word(word: &str) -> Option<Self> {
        FORMATS.into_iter().find(|f| f.word().eq_ignore_ascii_case(word))
    }

    /// By the size of a file with nothing but sectors in it.
    pub fn of_size(code: Code, bytes: u64) -> Option<Self> {
        FORMATS.into_iter().find(|f| f.code == code && f.bytes() as u64 == bytes)
    }

    pub fn sectors(&self, cylinder: u8) -> u8 {
        if self.code == Code::Commodore { gcr::ZONES[gcr::zone(cylinder)].0 } else { self.sectors }
    }

    pub fn cells(&self, cylinder: u8) -> u32 {
        if self.code == Code::Commodore { gcr::ZONES[gcr::zone(cylinder)].1 } else { self.cells }
    }

    /// The number of the first sector.
    pub fn first(&self) -> u8 {
        u8::from(self.code == Code::Ibm)
    }

    /// Sectors before this track.
    fn before(&self, cylinder: u8, head: u8) -> usize {
        let whole: usize = (0..cylinder).map(|c| usize::from(self.sectors(c)) * usize::from(self.heads)).sum();
        whole + usize::from(head) * usize::from(self.sectors(cylinder))
    }

    /// Of a file.
    pub fn bytes(&self) -> usize {
        self.before(self.cylinders, 0) * usize::from(self.size)
    }

    /// Where a track is in a file.
    pub fn place(&self, cylinder: u8, head: u8) -> Range<usize> {
        let (from, size) = (self.before(cylinder, head), usize::from(self.size));
        from * size..(from + usize::from(self.sectors(cylinder))) * size
    }

    /// What of a track's sectors can be read from this, added to what is known already. Sectors of other cylinders aren't taken: they say where the head
    /// really is.
    pub fn find(&self, reading: &Reading, cylinder: u8, found: &mut Sectors) {
        for firm in [false, true] {
            found.add(self.code, reading, self.cells(cylinder), firm);
            if found.missing(self, cylinder).is_empty() {
                break;
            }
        }
    }

    /// A track with these bytes, as cells. `id`: what a disk of Commodore's has for a name.
    pub fn lay(&self, cylinder: u8, head: u8, data: &[u8], id: [u8; 2]) -> Bits {
        let data: Vec<&[u8]> = data.chunks(usize::from(self.size)).collect();
        match self.code {
            Code::Ibm => mfm::ibm(self.cells as usize, cylinder, head, &data),
            Code::Amiga => mfm::amiga(self.cells as usize, cylinder * 2 + head, &data),
            Code::Commodore => gcr::track(self.cells(cylinder) as usize, cylinder, &data, id),
        }
    }

    /// Those cells as a turn of this drive. Inner tracks of MFM push changes apart that are close together: they are written nearer to each other.
    pub fn turn(&self, bits: &Bits, cylinder: u8, ticks: u32, hz: u32) -> Turn {
        const AHEAD_NS: u64 = 140;
        let inner = self.code != Code::Commodore && cylinder >= self.cylinders / 2;
        let ahead = if inner { (AHEAD_NS * u64::from(hz) / 1_000_000_000) as u32 } else { 0 };
        Turn::of(bits, ticks, ahead)
    }
}

/// A sector, as it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sector {
    /// What its header says.
    pub cylinder: u8,
    pub head: u8,
    pub number: u8,
    pub data: Vec<u8>,
    /// Its sums are right.
    pub good: bool,
    /// Commodore's disks have a name in every header.
    pub id: [u8; 2],
    /// The cells from where its header begins until its data end.
    pub span: Range<usize>,
}

/// Everything that was found of a track, each sector once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sectors(pub Vec<Sector>);

/// So many different ones aren't on any track.
const MOST: usize = 256;

impl Sectors {
    /// What a reading has if a turn has so many cells.
    pub fn add(&mut self, code: Code, reading: &Reading, cells: u32, firm: bool) {
        // Without an index hole nobody knows the speed: as usual, 300 turns in a minute.
        let turn = reading.turn().unwrap_or(reading.hz / 5);
        let bits = reading.cells(((u64::from(turn) << 8) / u64::from(cells.max(1))) as u32, firm);
        find(code, &bits).into_iter().for_each(|s| self.take(s));
    }

    /// A good one stays, whatever comes later.
    pub fn take(&mut self, new: Sector) {
        match self.0.iter().position(|s| (s.cylinder, s.head, s.number) == (new.cylinder, new.head, new.number)) {
            Some(at) if !self.0[at].good => self.0[at] = new,
            None if self.0.len() < MOST => self.0.push(new),
            _ => (),
        }
    }

    pub fn get(&self, cylinder: u8, number: u8) -> Option<&Sector> {
        self.0.iter().filter(|s| s.cylinder == cylinder && s.number == number).max_by_key(|s| s.good)
    }

    /// The numbers that aren't there, or only damaged.
    pub fn missing(&self, format: &Format, cylinder: u8) -> Vec<u8> {
        let is_whole = |n: &u8| self.get(cylinder, *n).is_some_and(|s| s.good && s.data.len() == usize::from(format.size));
        (format.first()..format.first() + format.sectors(cylinder)).filter(|n| !is_whole(n)).collect()
    }

    /// The bytes of a track, zeros where nothing is known. A damaged sector is better than none.
    pub fn bytes(&self, format: &Format, cylinder: u8) -> Vec<u8> {
        let size = usize::from(format.size);
        let mut all = vec![0; size * usize::from(format.sectors(cylinder))];
        for (to, number) in all.chunks_mut(size).zip(format.first()..) {
            if let Some(s) = self.get(cylinder, number).filter(|s| s.data.len() == size) {
                to.copy_from_slice(&s.data);
            }
        }
        all
    }

    /// The cylinder that most of them say they are on.
    pub fn cylinder(&self) -> Option<u8> {
        let count = |c| self.0.iter().filter(|s| s.cylinder == c).count();
        self.0.iter().map(|s| s.cylinder).max_by_key(|c| count(*c))
    }
}

/// How far a turn has to be turned, in ticks, so that it can be written from the index hole on: on many disks a sector lies across the place where the hole is, as their
/// drives don't look for it, and writing would begin and end in the middle of it. `None`: it is good as it is, or nobody knows better.
pub fn seam(reading: &Reading, code: Code, cells: u32) -> Option<u32> {
    /// Cells on both sides that are left alone: no two turns are the same.
    const ROOM: usize = 50;
    let one = Reading { hz: reading.hz, turns: vec![reading.turns.first()?.clone()], index: true };
    let turn = one.turn()?;
    let bits = one.cells(((u64::from(turn) << 8) / u64::from(cells.max(1))) as u32, false);
    let len = *bits.marks.get(1)?;
    let mut spans: Vec<_> = find(code, &bits).into_iter().map(|s| s.span).filter(|s| s.start < len).collect();
    spans.sort_by_key(|s| s.start);
    let (first, last) = (spans.first()?, spans.last()?);
    if first.start >= ROOM && last.end + ROOM <= len {
        return None;
    }
    // Between each and the next one, the last one's being the first in the next turn.
    let next = spans.iter().skip(1).map(|s| s.start).chain([first.start + len]);
    let (room, middle) = spans.iter().zip(next).map(|(s, next)| (next.saturating_sub(s.end), (s.end + next) / 2)).max()?;
    (room > 0).then(|| ((middle % len) as u64 * u64::from(turn) / len.max(1) as u64) as u32)
}

fn find(code: Code, bits: &Bits) -> Vec<Sector> {
    match code {
        Code::Ibm => mfm::find_ibm(bits),
        Code::Amiga => mfm::find_amiga(bits),
        Code::Commodore => gcr::find(bits),
    }
}

/// What kind of track this is: the code that finds the most good sectors, and how many cells it has in a turn.
pub fn recognise(reading: &Reading) -> Option<(Code, u32, Sectors)> {
    let tries = [(Code::Ibm, 100_000), (Code::Ibm, 166_666), (Code::Ibm, 200_000), (Code::Amiga, 100_000), (Code::Amiga, 200_000)];
    let zones = gcr::ZONES.iter().map(|z| (Code::Commodore, z.1));
    let found = tries.into_iter().chain(zones).map(|(code, cells)| {
        let mut all = Sectors::default();
        all.add(code, reading, cells, false);
        (code, cells, all)
    });
    let good = |all: &Sectors| all.0.iter().filter(|s| s.good).count();
    let best = found.fold(None::<(usize, _)>, |best, new| {
        let n = good(&new.2);
        if n > best.as_ref().map_or(0, |b| b.0) { Some((n, new)) } else { best }
    });
    best.map(|(_, (code, cells, all))| match (code, all.cylinder()) {
        // The clock follows that of another zone, too.
        (Code::Commodore, Some(cylinder)) => (code, gcr::ZONES[gcr::zone(cylinder)].1, all),
        _ => (code, counted(reading, cells), all),
    })
}

/// How many cells a turn of MFM really has: the clock follows from 1.2 MB to 1.44 MB, and reads one as the other.
fn counted(reading: &Reading, cells: u32) -> u32 {
    let Some(turn) = reading.turn() else { return cells };
    let bits = reading.cells(((u64::from(turn) << 8) / u64::from(cells.max(1))) as u32, false);
    let Some(n) = bits.marks.get(1).zip(bits.marks.first()).and_then(|(b, a)| b.checked_sub(*a)) else { return cells };
    [100_000, 166_666, 200_000].into_iter().min_by_key(|c: &u32| c.abs_diff(n as u32)).unwrap_or(cells)
}

/// The disk of a PC that has such a first cylinder. `second`: what its other side has, `wide`: a second look said that it has 48 tracks in an inch.
pub fn pc_disk(cells: u32, first: &Sectors, second: bool, wide: bool) -> Option<Format> {
    let most = first.0.iter().filter(|s| s.good && s.cylinder == 0 && s.data.len() == 512).map(|s| s.number).max()?;
    let fits = |f: &&Format| f.code == Code::Ibm && f.cells == cells && f.sectors == most && f.wide == wide && (f.heads == 2) == second;
    FORMATS.iter().find(fits).copied()
}
