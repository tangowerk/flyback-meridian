//! What is on a disk: the sectors of an image, or whole tracks as strings of bits, each as long and as dense as it is. Files of the second kind
//! are extended ADFs (bits), SCP (times between the changes of the field, as a real drive has seen them) and IPF (`ipf.rs`).

use alloc::{sync::Arc, vec::Vec};

use crate::floppy::{TRACK, TRACKS};
use crate::ipf;

/// Of one track, 11 sectors.
pub const TRACK_DATA: usize = 11 * 512;
/// In bits. The longest that disks were made with are some 110,000.
pub const LONGEST: usize = 130_000;
const SHORTEST: usize = 1000;
/// So many bits have a time of their own.
pub(crate) const BLOCK: usize = 256;
/// Colour clocks of a bit where nothing else is known, and of a turn.
const BIT: usize = 7;
pub(crate) const TURN: u64 = crate::paula::CLOCK / 5;

/// The bits of a track, which goes on at its beginning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ring {
    pub bits: Arc<[u8]>,
    pub len: usize,
    /// Colour clocks of each `BLOCK` bits; none: the usual ones.
    pub(crate) pace: Arc<[u16]>,
    /// Bits that are read otherwise each time: from where, and how many, in this order.
    pub(crate) weak: Arc<[(u32, u32)]>,
    /// Some bits are meant to be longer than others.
    pub(crate) is_uneven: bool,
}

/// No pace of its own, or nothing weak. Not `Arc::default`: all empty ones share a counter among the program's variables, which a machine must not touch.
pub(crate) fn no_pace<T>() -> Arc<[T]> {
    Arc::new([])
}

impl Ring {
    pub(crate) fn new(bits: &[u8], len: usize) -> Option<Self> {
        let mut bits: Vec<u8> = bits.get(..len.div_ceil(8))?.into();
        if !(SHORTEST..=LONGEST).contains(&len) {
            return None;
        }
        if let Some(last) = bits.last_mut().filter(|_| !len.is_multiple_of(8)) {
            *last &= !(0xFF >> (len % 8));
        }
        Some(Self { bits: bits.into(), len, pace: no_pace(), weak: no_pace(), is_uneven: false })
    }
}

/// How long the byte at this bit takes. It may begin in one block, or at the end of the track, and end in the next.
pub(crate) fn time(pace: &[u16], len: usize, at: usize) -> u64 {
    let block = at / BLOCK;
    let Some(all) = pace.get(block) else { return 8 * BIT as u64 };
    let bits = (len - block * BLOCK).min(BLOCK);
    let until = |bit: usize| *all as usize * bit / bits;
    let (from, to) = (at % BLOCK, at % BLOCK + 8);
    if to <= bits {
        return (until(to) - until(from)) as u64;
    }
    let next = if (block + 1) * BLOCK < len { block + 1 } else { 0 };
    let long = (len - next * BLOCK).min(BLOCK);
    let more = pace.get(next).map_or(BIT * (to - bits), |all| *all as usize * (to - bits) / long);
    (*all as usize - until(from) + more) as u64
}

#[derive(Clone, Debug, Default)]
pub enum Medium {
    /// Nothing was ever written there.
    #[default]
    Empty,
    /// The usual ones.
    Sectors(Arc<[u8]>),
    Bits(Ring),
}

#[derive(Clone, Debug)]
pub enum Disk {
    /// An image as it is.
    Sectors(Arc<[u8]>),
    Tracks(Arc<[Medium]>),
    /// Its tracks are made when the head gets there.
    Original(ipf::Image),
}

impl From<Vec<u8>> for Disk {
    fn from(image: Vec<u8>) -> Self {
        Disk::Sectors(image.into())
    }
}

fn long(data: &[u8], at: usize) -> Option<usize> {
    data.get(at..)?.first_chunk().map(|b| u32::from_be_bytes(*b) as usize)
}

fn little(data: &[u8], at: usize) -> Option<usize> {
    long(data, at).map(|n| (n as u32).swap_bytes() as usize)
}

const CUT: &str = "the file is damaged or cut off";
const EMPTY: &str = "there is nothing on this disk";
const DENSE: &str = "disks of high density don't fit into an Amiga 500";

impl Disk {
    /// By what is in the file, whatever its name.
    pub fn read(data: &[u8]) -> Result<Self, &'static str> {
        let tracks = if data.starts_with(b"UAE-1ADF") {
            extended(data)?
        } else if data.starts_with(b"UAE--ADF") {
            first_extended(data).ok_or(CUT)?
        } else if data.starts_with(b"SCP") {
            flux(data)?
        } else if data.starts_with(b"CAPS") {
            let image = ipf::Image::read(data)?;
            return if image.is_empty() { Err(EMPTY) } else { Ok(Disk::Original(image)) };
        } else {
            // Some have a few tracks more than the usual 80.
            let whole = data.len().is_multiple_of(2 * TRACK_DATA) && (80..=TRACKS / 2).contains(&(data.len() / (2 * TRACK_DATA)));
            return if whole { Ok(Disk::Sectors(data.into())) } else { Err("not the size of a disk") };
        };
        if tracks.iter().all(|t| matches!(t, Medium::Empty)) { Err(EMPTY) } else { Ok(Disk::Tracks(tracks.into())) }
    }

    /// The sectors of a track, if it is one of those.
    pub(crate) fn sectors(&self, track: usize) -> Option<&[u8]> {
        match self {
            Disk::Sectors(image) => Some(image.get(track * TRACK_DATA..).map_or(&[], |t| &t[..t.len().min(TRACK_DATA)])),
            Disk::Tracks(tracks) => if let Some(Medium::Sectors(data)) = tracks.get(track) { Some(data) } else { None },
            Disk::Original(_) => None,
        }
    }

    pub(crate) fn bits(&self, track: usize) -> Option<Ring> {
        let medium = match self {
            Disk::Sectors(_) => return None,
            Disk::Tracks(tracks) => tracks.get(track)?.clone(),
            Disk::Original(image) => image.track(track),
        };
        if let Medium::Bits(ring) = medium { Some(ring) } else { None }
    }

    /// Its tracks may begin anywhere, and none of its bytes need to begin where those of the drive do.
    pub(crate) fn is_loose(&self) -> bool {
        !matches!(self, Disk::Sectors(_))
    }

    /// What it takes in memory.
    pub fn size(&self) -> usize {
        match self {
            Disk::Sectors(image) => image.len(),
            Disk::Tracks(tracks) => tracks.iter().map(|t| match t {
                Medium::Empty => 0,
                Medium::Sectors(data) => data.len(),
                Medium::Bits(ring) => ring.bits.len() + 2 * ring.pace.len(),
            }).sum(),
            Disk::Original(image) => image.size(),
        }
    }
}

fn usual(data: &[u8]) -> Result<Medium, &'static str> {
    match data.len() {
        0 => Ok(Medium::Empty),
        TRACK_DATA => Ok(Medium::Sectors(data.into())),
        n if n == 2 * TRACK_DATA => Err(DENSE),
        _ => Err(CUT),
    }
}

/// Of each track: its kind, the size of its data, and how many bits of these are one turn.
fn extended(data: &[u8]) -> Result<Vec<Medium>, &'static str> {
    let count = long(data, 8).ok_or(CUT)? & 0xFFFF;
    let mut at = 12 + 12 * count;
    let mut tracks = Vec::new();
    // What is beyond the reach of a drive doesn't count.
    for i in 0..count.min(TRACKS) {
        let head = |n: usize| long(data, 12 + 12 * i + 4 * n).ok_or(CUT);
        let (kind, size, bits) = (head(0)? & 0xFF, head(1)?, head(2)?);
        let end = at.checked_add(size).ok_or(CUT)?;
        let track = data.get(at..end).ok_or(CUT)?;
        tracks.push(match kind {
            // There may be room for more than is used.
            0 => usual(if bits > 0 { track.get(..bits / 8).ok_or(CUT)? } else { track })?,
            1 if bits == 0 => Medium::Empty,
            1 if bits > LONGEST => return Err(DENSE),
            1 => Medium::Bits(Ring::new(track, bits).ok_or(CUT)?),
            _ => return Err("a kind of extended ADF that isn't known"),
        });
        at = end;
    }
    Ok(tracks)
}

/// The older kind: 160 tracks, each with its sync word, which isn't in the data, or 0 for the usual sectors.
fn first_extended(data: &[u8]) -> Option<Vec<Medium>> {
    let mut at = 8 + 160 * 4;
    let mut tracks = Vec::new();
    for i in 0..160 {
        let head = long(data, 8 + 4 * i)?;
        let size = head & 0xFFFF;
        // Some lack the end of their last track.
        let mut track = data.get(at..(at + size).min(data.len()))?.to_vec();
        if track.is_empty() && size > 0 {
            return None;
        }
        track.resize(size, 0);
        at += size;
        tracks.push(if head >> 16 == 0 {
            usual(&track).ok()?
        } else if track.is_empty() {
            Medium::Empty
        } else {
            let bits = [&data[8 + 4 * i..][..2], &track].concat();
            Medium::Bits(Ring::new(&bits, 8 * bits.len())?)
        });
    }
    Some(tracks)
}

/// SCP: for every track some turns, of which the first one is taken.
fn flux(data: &[u8]) -> Result<Vec<Medium>, &'static str> {
    const TABLE: usize = 16;
    let head = data.get(..TABLE).ok_or(CUT)?;
    let (kind, turns, flags, width) = (head[4], head[5], head[8], head[9]);
    if kind == 8 {
        return Err(DENSE);
    }
    if turns == 0 || flags & 0x40 != 0 || !matches!(width, 0 | 16) {
        return Err("a kind of SCP file that isn't known");
    }
    let mut tracks = Vec::new();
    for i in 0..TRACKS {
        let start = little(data, TABLE + 4 * i).ok_or(CUT)?;
        if start == 0 {
            tracks.push(Medium::Empty);
            continue;
        }
        let track = data.get(start..).filter(|t| t.starts_with(b"TRK")).ok_or(CUT)?;
        let (turn, count, from) = (little(track, 4).ok_or(CUT)?, little(track, 8).ok_or(CUT)?, little(track, 12).ok_or(CUT)?);
        // At most 4 GB each.
        let changes = track.get(from..from + 2 * count).ok_or(CUT)?;
        tracks.push(follow(changes.as_chunks::<2>().0, turn as u64).map_or(Medium::Empty, Medium::Bits));
    }
    Ok(tracks)
}

/// The bits of one turn: a clock follows the changes, as in a drive's controller. `turn`: how long it was, in the unit of the changes. An Amiga's
/// drive takes 200 ms for it, whatever this one took.
#[inline(never)]
fn follow(changes: &[[u8; 2]], turn: u64) -> Option<Ring> {
    // In 1/256. In 200 ms there are 100,000 of the usual bits.
    let usual = (turn as i64) * 256 / 100_000;
    // Less can't be told apart, more isn't a turn.
    if !(20 * 256..256 * 256).contains(&usual) {
        return None;
    }
    let (mut bit, mut since) = (usual, 0);
    let (mut bits, mut len) = (Vec::new(), 0);
    let (mut now, mut told, mut pace, mut zeros) = (0, 0, Vec::new(), 0);
    let clocks = |time: i64| time.max(0) as u64 * TURN / (turn * 256);
    // The end first: the clock has to be right where the track begins, and the ring to fit together.
    let before = changes.len().saturating_sub(2000);
    let of = |change: &[u8; 2]| match u16::from_be_bytes(*change) {
        // None within 65535: the next one counts from there.
        0 => 65_536,
        n => n as i64,
    };
    // From the last change to the end of the turn. The first one is counted from there, but these zeros belong to the end: some programs are
    // ready so soon after the index that a few bits matter.
    let rest = (turn as i64 - changes.iter().map(of).sum::<i64>()).max(0);
    for (i, change) in (before..changes.len()).map(|i| (None, i)).chain((0..changes.len()).map(|i| (Some(i), i))) {
        let time = 256 * (of(&changes[change]) + if i == Some(0) { rest } else { 0 });
        since += time;
        if i.is_some() {
            now += if i == Some(0) { time - rest * 256 } else { time };
        }
        if changes[change] == [0; 2] {
            continue;
        }
        let n = (since + bit / 2) / bit;
        if n == 0 {
            continue;
        }
        let late = since - n * bit;
        if i.is_some() {
            let mut new = n;
            if len == 0 {
                zeros = ((rest * 256 + bit / 2) / bit).min(n - 1);
                new -= zeros;
            }
            if len + (new + zeros) as usize > LONGEST {
                return None;
            }
            for left in (0..new).rev() {
                if len % 8 == 0 {
                    bits.push(0);
                }
                if left == 0 {
                    bits[len / 8] |= 0x80 >> (len % 8);
                }
                len += 1;
                if len % BLOCK == 0 {
                    let until = clocks(now - late - left * bit).max(told);
                    pace.push((until - told).clamp(1000, 4000) as u16);
                    told = until;
                }
            }
        }
        // After a gap nothing is known about the clock.
        bit += if n <= 4 { late / 20 } else { (usual - bit) / 20 };
        bit = bit.clamp(usual * 86 / 100, usual * 114 / 100);
        since = late * 2 / 5;
    }
    for left in (0..zeros).rev() {
        len += 1;
        if len % BLOCK == 0 {
            let until = clocks(turn as i64 * 256 - left * bit).max(told);
            pace.push((until - told).clamp(1000, 4000) as u16);
            told = until;
        }
    }
    bits.resize(len.div_ceil(8), 0);
    if !len.is_multiple_of(BLOCK) {
        let rest = (len % BLOCK) as u64;
        pace.push((TURN.saturating_sub(told)).clamp(4 * rest, 16 * rest) as u16);
    }
    let mut ring = Ring::new(&bits, len)?;
    ring.pace = pace.into();
    Some(ring)
}

/// What a head hears where nothing was written.
pub(crate) const SILENCE: usize = 8 * TRACK;

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::floppy::encode;

    /// The changes on a track, in 25 ns: `speed` in percent, and how far each may be off.
    fn changes(ring: &Ring, speed: usize, off: usize) -> (Vec<u8>, usize) {
        let (mut out, mut turn, mut n, mut since, mut before) = (Vec::new(), 0, 1u32, 0, 0);
        for at in 0..ring.len {
            // Never quite as fast as it was.
            let wave = (at % 20_000).abs_diff(10_000) / 5000;
            since += 80 * 100 / speed + wave - 1;
            if at + 1 == ring.len {
                // Up to the end nothing happens any more.
                turn += since - before;
            } else if ring.bits[at / 8] << (at % 8) & 0x80 != 0 {
                n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let late = (n >> 16) as usize % (off + 1);
                let time = since + late - before;
                (before, since) = (late, 0);
                turn += time;
                out.extend((time >> 16 << 16 != 0).then_some([0; 2]).into_iter().flatten().chain((time as u16).to_be_bytes()));
            }
        }
        (out, turn)
    }

    #[test]
    fn a_clock_follows_the_changes() {
        let mut track = Vec::new();
        encode(&(0..TRACK_DATA).map(|i| (i * i / 7) as u8).collect::<Vec<_>>(), 5, &mut track);
        // Three zeros go over its end.
        track.extend([0xAA, 0xA9, 0x54]);
        let ring = Ring::new(&track, 8 * track.len()).unwrap();
        for (speed, off) in [(100, 0), (100, 20), (97, 16), (103, 16), (120, 8)] {
            let (flux, turn) = changes(&ring, speed, off);
            let found = follow(flux.as_chunks().0, turn as u64).unwrap();
            assert!(found.len == ring.len && found.bits == ring.bits, "{speed} {off}: {} of {}", found.len, ring.len);
            let turn: u64 = (0..found.len / 8).map(|i| time(&found.pace, found.len, 8 * i)).sum();
            assert!(turn.abs_diff(TURN) < 200, "{turn}");
            // Over the end again and again, from any bit: no byte is faster than the others.
            let (mut at, mut all) = (0, 0);
            for _ in 0..found.len {
                let byte = time(&found.pace, found.len, at);
                assert!((50..64).contains(&byte), "{byte} at {at}");
                (at, all) = ((at + 8) % found.len, all + byte);
            }
            assert!(all.abs_diff(8 * TURN) < 2000, "{all}");
        }
        // Nothing for a while, or at all.
        let gap = [vec![[0, 80]; 40_000], vec![[0; 2]; 70], vec![[0, 80]; 1000]].concat();
        assert!(follow(&gap, 41_000 * 80 + 70 * 65_536).is_some());
        assert!(follow(&[], 8_000_000).is_none() && follow(&[[0; 2]; 122], 122 << 16).is_none() && follow(&[[0, 1]; 9], 0).is_none());
    }
}
