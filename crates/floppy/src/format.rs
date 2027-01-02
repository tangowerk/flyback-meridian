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

    /// Whether a disk of this kind has such a sector there.
    fn has(&self, s: &Sector, cylinder: u8) -> bool {
        s.cylinder == cylinder && s.size == self.size && cylinder < self.cylinders && (self.first()..self.first() + self.sectors(cylinder)).contains(&s.number)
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

    /// What of a track's sectors can be read from this, added to what is known already. Sectors of other cylinders don't count as this track's: they say
    /// where the head really is. Those of the other side aren't taken: a drive that doesn't change sides would give the first one twice.
    pub fn find(&self, reading: &Reading, (cylinder, head): (u8, u8), found: &mut Sectors) {
        for firm in [false, true] {
            found.add(self.code, reading, self.cells(cylinder), firm);
            found.keep(self.code, head);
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
    /// So many bytes its header promises. The data are empty if none were found behind it.
    pub size: u16,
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
            Some(at) if !self.0[at].good && (new.good || !new.data.is_empty()) => self.0[at] = new,
            None if self.0.len() < MOST => self.0.push(new),
            _ => (),
        }
    }

    pub fn get(&self, cylinder: u8, number: u8) -> Option<&Sector> {
        self.0.iter().filter(|s| s.cylinder == cylinder && s.number == number).max_by_key(|s| s.good)
    }

    /// Only what says that it is on this side. Commodore's headers don't say it.
    pub fn keep(&mut self, code: Code, head: u8) {
        self.0.retain(|s| code == Code::Commodore || s.head == head);
    }

    /// Those that no such disk has there: with other numbers, of another size, or of another track.
    pub fn strange(&self, format: &Format, cylinder: u8) -> usize {
        self.0.iter().filter(|s| !format.has(s, cylinder)).count()
    }

    /// How many can't be read: what this kind of disk has there and isn't good, and whatever else has a header and no good data.
    pub fn lost(&self, format: Option<&Format>, cylinder: u8, head: u8) -> usize {
        let Some(f) = format.filter(|f| cylinder < f.cylinders && head < f.heads) else { return self.0.iter().filter(|s| !s.good).count() };
        let mut own = self.clone();
        own.keep(f.code, head);
        own.missing(f, cylinder).len() + self.0.iter().filter(|s| !s.good && !(f.has(s, cylinder) && (f.code == Code::Commodore || s.head == head))).count()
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
    let mut spans: Vec<_> = find(code, &bits).into_iter().filter(|s| !s.data.is_empty()).map(|s| s.span).filter(|s| s.start < len).collect();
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

/// So many headers without good data behind any of them are a track all the same.
const HEADERS: usize = 3;

/// What kind of track this is: the code that finds the most good sectors, or else headers, and how many cells it has in a turn.
pub fn recognise(reading: &Reading) -> Option<(Code, u32, Sectors)> {
    let tries = [(Code::Ibm, 100_000), (Code::Ibm, 166_666), (Code::Ibm, 200_000), (Code::Amiga, 100_000), (Code::Amiga, 200_000)];
    let zones = gcr::ZONES.iter().map(|z| (Code::Commodore, z.1));
    let found = tries.into_iter().chain(zones).map(|(code, cells)| {
        let mut all = Sectors::default();
        all.add(code, reading, cells, false);
        (code, cells, all)
    });
    let count = |all: &Sectors| (all.0.iter().filter(|s| s.good).count(), all.0.len());
    let best = found.fold(None::<(_, _)>, |best, new| {
        let n = count(&new.2);
        if (n.0 > 0 || n.1 >= HEADERS) && best.as_ref().is_none_or(|b| n > b.0) { Some((n, new)) } else { best }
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

/// A track that was looked at: where the head was, in tracks of the disk, and what it found.
pub struct Seen {
    pub cylinder: u8,
    pub head: u8,
    pub cells: u32,
    pub all: Sectors,
}

/// What the first sector of a PC's or an Atari's disk says of it: tracks, sides, sectors. `None`: nothing that could be true.
fn boot(data: &[u8]) -> Option<(u16, u16, u16)> {
    let word = |at: usize| data.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let (size, all, sectors, heads) = (word(11)?, word(19)?, word(24)?, word(26)?);
    if size != 512 || !(1..=36).contains(&sectors) || !(1..=2).contains(&heads) || all % (sectors * heads) != 0 {
        return None;
    }
    Some((all / (sectors * heads), heads, sectors)).filter(|b| (30..=90).contains(&b.0))
}

/// The disk of a PC that has such tracks, or why nobody can be sure: whoever guesses too few sectors or tracks loses the others without a word. Headers count,
/// whether the data behind them are good or not. `wide`: whether it has 48 tracks in an inch, if that is known.
pub fn pc_disk(seen: &[Seen], wide: Option<bool>) -> Result<Format, String> {
    let is_dense = |s: &&Seen| s.cells > 150_000;
    let dense: Vec<&Seen> = seen.iter().filter(is_dense).collect();
    let cells = match dense.first() {
        None => 100_000,
        Some(first) if dense.len() == seen.len() && dense.iter().all(|s| s.cells == first.cells) => first.cells,
        _ => return Err("its tracks are written with different densities".into()),
    };
    // The numbers of each track.
    let numbers: Vec<Vec<u8>> = seen.iter().map(|s| {
        let mut all: Vec<u8> = s.all.0.iter().filter(|x| (x.cylinder, x.head, x.size) == (s.cylinder, s.head, 512)).map(|x| x.number).collect();
        all.sort_unstable();
        all
    }).filter(|all| !all.is_empty()).collect();
    let most = numbers.iter().filter_map(|n| n.last().copied()).max().ok_or("its sectors aren't those of a PC")?;
    let says = seen.iter().filter(|s| (s.cylinder, s.head) == (0, 0)).find_map(|s| boot(&s.all.0.iter().find(|x| x.good && x.number == 1)?.data));
    let with = numbers.iter().filter(|n| n.last() == Some(&most)).count();
    // All from 1 on, and fewer than others have.
    let less = numbers.iter().filter(|n| n.last() < Some(&most) && n.iter().copied().eq(1..=n.len() as u8)).count();
    if with == 1 && less > 1 {
        return Err("its tracks have different numbers of sectors".into());
    }
    let second = seen.iter().filter(|s| s.head == 1 && !s.all.0.is_empty());
    let two = second.clone().any(|s| s.all.0.iter().any(|x| x.head == 1));
    if !two && second.count() > 0 {
        return Err("both sides say that they are the first one".into());
    }
    let heads = 1 + u8::from(two);
    let fits = |f: &&Format| f.code == Code::Ibm && (f.cells, f.sectors, f.heads) == (cells, most, heads) && wide.is_none_or(|w| f.wide == w);
    let all: Vec<Format> = FORMATS.iter().filter(fits).copied().collect();
    let sides = if two { "two sides" } else { "one side" };
    if let Some((tracks, h, n)) = says {
        let same = |f: &&Format| (f.cylinders.into(), f.heads.into(), f.sectors.into()) == (tracks, h, n);
        return all.iter().find(same).copied().ok_or_else(|| {
            let found = match wide {
                Some(wide) => alloc::format!("{} tracks, ", if wide { 40 } else { 80 }),
                None => String::new(),
            };
            alloc::format!("its first sector says {tracks} tracks, {h} side{}, {n} sectors, but found were {found}{sides}, {most} sectors", if h == 1 { "" } else { "s" })
        });
    }
    match &all[..] {
        [] => Err(alloc::format!("{most} sectors in a track and {sides} are none of those that it knows")),
        _ if with < 2 => Err("too few of its tracks can be read".into()),
        [one] => Ok(*one),
        _ => Err("nothing on it says whether it has 40 or 80 tracks".into()),
    }
}
