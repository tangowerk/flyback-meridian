//! The files on the disk in a running C64's drive.

use alloc::{format, string::{String, ToString}, sync::Arc, vec, vec::Vec};
use core::task::Poll;

use badline_core::media::d64::{encode_track, offset, sectors};
use badline_core::media::{Disk, FluxTrack, Track, gcr, speed_zone, track_bytes};
use badline_core::vdrive::fs::{self, Image};
use badline_core::vdrive::host::{cbm_name, host_name};
use luneo_beam_home::{Answer, Entry, Fault, Kind};

use super::C64;
use crate::inside::{Files, entry};

/// Remembers what was found on the disk: the flux on it says it only after some computing. A part of it in each step.
#[derive(Default)]
pub(super) struct Seen {
    disk: Option<Sectors>,
    /// New tracks for the disk, and what to write with them.
    writing: Option<Writing>,
}

/// A copy of the machine finds it out again: copies are made for every picture, and seldom looked into.
impl Clone for Seen {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// A disk as a computer sees it.
struct Sectors {
    /// What the tracks were when they were read; as long as they are the same nothing has to be read again.
    from: Vec<Option<Arc<Vec<u32>>>>,
    formats: Vec<Option<(u8, u8)>>,
    /// Of the track that is being read.
    bits: Option<(u8, Arc<Vec<u32>>, Track)>,
    image: Image,
}

struct Writing {
    change: Change,
    image: Image,
    /// Still to be made.
    left: Vec<u8>,
    made: Vec<(u8, FluxTrack)>,
}

/// Something to be done with the disk.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Change {
    Write(String, u64, Vec<u8>),
    Remove(String),
    Rename(String, String),
}

/// What there is on a disk, with a name for each that no other has.
fn files(image: &Image) -> Vec<(String, fs::Entry)> {
    let mut files: Vec<(String, fs::Entry)> = Vec::new();
    for e in image.entries().into_iter().filter(|e| e.ftype() != fs::DEL) {
        let name = host_name(&e.name, e.ftype());
        let (stem, ending) = name.rsplit_once('.').unwrap_or((&name, ""));
        let ending = if e.ftype() == fs::REL { "rel" } else { ending };
        let name = (1..).map(|n| if n == 1 { format!("{stem}.{ending}") } else { format!("{stem}~{n}.{ending}") });
        let name = name.into_iter().find(|n| !files.iter().any(|(f, _)| f.eq_ignore_ascii_case(n)));
        files.push((name.unwrap_or_default(), e));
    }
    files.sort_by_cached_key(|(name, _)| name.to_ascii_lowercase());
    files
}

fn file(image: &Image, name: &str) -> Result<fs::Entry, Fault> {
    files(image).into_iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, e)| e).ok_or(Fault::NotFound)
}

fn contents(image: &Image, e: &fs::Entry) -> Result<Vec<u8>, Fault> {
    image.read_chain(e.first).map_err(|_| Fault::Other("the disk can't be read there".to_string()))
}

fn file_entry(image: &Image, name: &str, e: &fs::Entry) -> Entry {
    entry(name, Kind::File, image.read_chain(e.first).map_or(e.blocks as usize * 254, |d| d.len()))
}

/// Name and type for the disk.
fn disk_name(name: &str) -> Result<(Vec<u8>, u8), Fault> {
    let (stem, ending) = name.rsplit_once('.').unwrap_or((name, ""));
    let stem = if ["prg", "seq", "usr"].iter().any(|e| ending.eq_ignore_ascii_case(e)) { stem } else { name };
    if ending.eq_ignore_ascii_case("rel") {
        return Err(Fault::BadName);
    }
    // Our `_` is the C64's arrow to the left. What it has no letter for would be left out.
    let bytes: Vec<u8> = stem.chars().filter_map(|c| if c == '_' { Some(0x5F) } else { cbm_name(&String::from(c)).0.first().copied() }).collect();
    let bad = |b: &u8| b"\"*,:=?@".contains(b);
    if !(1..=16).contains(&bytes.len()) || bytes.len() != stem.chars().count() || bytes.iter().any(bad) {
        return Err(Fault::BadName);
    }
    Ok((bytes, cbm_name(name).1))
}

fn fault(code: fs::Code) -> Fault {
    if code == 72 { Fault::Full } else { Fault::Other(format!("the disk says error {code}")) }
}

impl Change {
    /// Does it, in memory.
    fn work(&self, image: &mut Image) -> Result<(), Fault> {
        if !image.formatted() {
            return Err(Fault::Other("the disk isn't formatted".to_string()));
        }
        let own = |image: &Image, name: &str| file(image, name).and_then(|e| if e.locked() || e.ftype() == fs::REL { Err(Fault::ReadOnly) } else { Ok(e) });
        match self {
            Change::Remove(name) => {
                let e = own(image, name)?;
                image.scratch(&e);
            }
            Change::Rename(from, to) => {
                let e = own(image, from)?;
                if !from.eq_ignore_ascii_case(to) && file(image, to).is_ok() {
                    return Err(Fault::Exists);
                }
                let (name, kind) = disk_name(to)?;
                if kind != e.ftype() {
                    return Err(Fault::BadName);
                }
                image.rename(&e, &name);
            }
            Change::Write(name, from, data) => {
                let (mut all, name, kind) = match own(image, name) {
                    Ok(e) => {
                        let old = if *from > 0 { contents(image, &e)? } else { Vec::new() };
                        image.scratch(&e);
                        (old, e.name.clone(), e.ftype())
                    }
                    Err(Fault::NotFound) if *from == 0 => {
                        let (name, kind) = disk_name(name)?;
                        (Vec::new(), name, kind)
                    }
                    Err(why) => return Err(why),
                };
                if *from > all.len() as u64 {
                    return Err(Fault::Other("a file has no gaps".to_string()));
                }
                all.truncate(*from as usize);
                all.extend(data);
                image.create(&name, kind, &all).map_err(fault)?;
            }
        }
        Ok(())
    }

    /// Whether it is this one, without a copy of the data.
    fn is(&self, other: &Asked) -> bool {
        match (self, other) {
            (Change::Write(a, f, d), Asked::Write(b, g, e)) => a == b && f == g && d == e,
            (Change::Remove(a), Asked::Remove(b)) => a == b,
            (Change::Rename(a, b), Asked::Rename(c, d)) => a == c && b == d,
            _ => false,
        }
    }
}

enum Asked<'a> {
    Write(&'a str, u64, &'a [u8]),
    Remove(&'a str),
    Rename(&'a str, &'a str),
}

impl Asked<'_> {
    fn change(&self) -> Change {
        match *self {
            Asked::Write(name, from, data) => Change::Write(name.to_string(), from, data.to_vec()),
            Asked::Remove(name) => Change::Remove(name.to_string()),
            Asked::Rename(from, to) => Change::Rename(from.to_string(), to.to_string()),
        }
    }
}

/// What was read from a track.
struct Read {
    sectors: Vec<Option<Vec<u8>>>,
    /// The two letters that it was formatted with; the drive compares them.
    format: Option<(u8, u8)>,
}

/// Bits of a track after its end, so that a sector may go on over it: more than a sector has with its header.
const OVER: usize = 7200;

/// The sectors in the bits of a track: as badline's `read_sectors`, which takes too long for one turn of the main loop.
fn read_track(bits: &Track, track: u8) -> Read {
    let mut read = Read { sectors: vec![None; sectors(track) as usize], format: None };
    let n = bits.bits as usize;
    if n < OVER {
        return read;
    }
    let mut data = bits.data.clone();
    data.resize((n + OVER).div_ceil(8) + 1, 0);
    (0..OVER).filter(|i| bits.bit(*i as u32)).for_each(|i| data[(n + i) / 8] |= 0x80 >> ((n + i) % 8));
    let bytes = |at: usize, count: usize| -> Vec<u8> {
        let data = &data[(at / 8).min(data.len())..(at / 8 + count + 1).min(data.len())];
        data.windows(2).map(|w| (u16::from_be_bytes([w[0], w[1]]) << (at % 8) >> 8) as u8).collect()
    };
    // The places behind each SYNC: ten ones or more.
    let (mut syncs, mut ones) = (Vec::new(), 0);
    for (i, byte) in data.iter().enumerate() {
        if *byte == 0xFF {
            ones += 8;
            continue;
        }
        for bit in 0..8 {
            if byte & 0x80 >> bit != 0 {
                ones += 1;
            } else if core::mem::take(&mut ones) >= 10 {
                syncs.push(i * 8 + bit);
            }
        }
    }
    for pair in syncs.windows(2) {
        let Some(h) = gcr::decode(&bytes(pair[0], 10)).filter(|h| h.len() == 8) else { continue };
        if h[0] != 0x08 || h[3] != track || h[1] != h[2] ^ h[3] ^ h[4] ^ h[5] {
            continue;
        }
        read.format = read.format.or(Some((h[5], h[4])));
        let Some(slot) = read.sectors.get_mut(h[2] as usize).filter(|s| s.is_none()) else { continue };
        if pair[1] - pair[0] > 80 * 8 {
            continue;
        }
        // The last of the bytes to fill it up are often cut off: the DOS stops writing before.
        let raw = bytes(pair[1], 325);
        let Some((whole, rest)) = raw.split_at_checked(320) else { continue };
        let (Some(mut block), Some(rest)) = (gcr::decode(whole), rest.get(..3).and_then(gcr::decode)) else { continue };
        block.extend(rest);
        if block.len() > 257 && block[0] == 0x07 && block[257] == block[1..257].iter().fold(0, |a, b| a ^ b) {
            *slot = Some(block[1..257].to_vec());
        }
    }
    read
}

impl Sectors {
    fn new(disk: &Disk) -> Self {
        let mut image = Image::blank();
        // Some disks go on after the last track of the DOS.
        if (36..=40).any(|t| !disk.tracks[2 * (t - 1)].flux.is_empty()) {
            image.tracks = 40;
        }
        let count = offset(image.tracks + 1, 0) / 256;
        (image.data, image.errors) = (vec![0; count * 256], Some(vec![1; count]));
        Self { from: vec![None; image.tracks as usize], formats: vec![None; image.tracks as usize], bits: None, image }
    }

    /// Half of the work for a track that isn't as before. True: there is none.
    fn step(&mut self, disk: &Disk) -> bool {
        let flux = |track: u8| &disk.tracks[2 * (track as usize - 1)];
        let as_before = |track: u8, from: &Option<Arc<Vec<u32>>>| from.as_ref().is_some_and(|f| Arc::ptr_eq(f, &flux(track).flux));
        let Some(track) = (1u8..).zip(&self.from).find(|(t, f)| !as_before(*t, f)).map(|(t, _)| t) else { return true };
        let now = flux(track);
        let Some((_, _, bits)) = self.bits.take().filter(|(t, f, _)| *t == track && Arc::ptr_eq(f, &now.flux)) else {
            let cells = if now.cells == 0 { track_bytes(speed_zone(track)) as u32 * 8 } else { 0 };
            self.bits = Some((track, now.flux.clone(), now.to_bits(cells, false)));
            return false;
        };
        let read = read_track(&bits, track);
        for (sector, data) in (0u8..).zip(read.sectors) {
            let at = offset(track, sector);
            if let Some(errors) = &mut self.image.errors {
                // Of a D64: the data isn't there.
                errors[at / 256] = if data.is_some() { 1 } else { 4 };
            }
            self.image.data[at..at + 256].copy_from_slice(&data.unwrap_or(vec![0; 256]));
        }
        self.formats[track as usize - 1] = read.format;
        self.from[track as usize - 1] = Some(now.flux.clone());
        false
    }
}

impl C64 {
    /// The disk's sectors as they are now.
    fn sectors(&mut self) -> Poll<Result<&Image, Fault>> {
        let Some(disk) = self.core.disk_mut(8) else { return Poll::Ready(Err(Fault::NotFound)) };
        let sectors = self.seen.disk.get_or_insert_with(|| Sectors::new(disk));
        if sectors.step(disk) { Poll::Ready(Ok(&sectors.image)) } else { Poll::Pending }
    }

    /// First everything is done in memory, then the tracks with changed sectors are made anew, and then the disk is taken out and put in
    /// again, so that the drive's DOS forgets what it knows of it.
    fn change(&mut self, asked: Asked) -> Answer<()> {
        if self.sectors()?.is_pending() {
            // The drive has written.
            self.seen.writing = None;
            return Poll::Pending;
        }
        let Some(known) = &self.seen.disk else { return Poll::Ready(Err(Fault::NotFound)) };
        if self.core.drive(8).is_none_or(|d| d.motor() || d.led()) {
            self.seen.writing = None;
            return Poll::Ready(Err(Fault::Other("the drive is running: let the game go on for a moment".to_string())));
        }
        let writing = match self.seen.writing.take().filter(|w| w.change.is(&asked)) {
            Some(writing) => self.seen.writing.insert(writing),
            None => {
                let (change, mut image) = (asked.change(), known.image.clone());
                change.work(&mut image)?;
                let of = |t: u8| offset(t, 0)..offset(t + 1, 0);
                let left: Vec<u8> = (1..=image.tracks).filter(|t| image.data[of(*t)] != known.image.data[of(*t)]).collect();
                // What can't be read would be lost.
                let bad = |t: &u8| (0..sectors(*t)).any(|s| known.image.read(*t, s).is_err());
                if left.iter().any(bad) {
                    return Poll::Ready(Err(Fault::ReadOnly));
                }
                self.seen.writing.insert(Writing { change, image, left, made: Vec::new() })
            }
        };
        let Some(disk) = self.core.disk_mut(8) else { return Poll::Ready(Err(Fault::NotFound)) };
        if let Some(track) = writing.left.pop() {
            let Some((id1, id2)) = known.formats[track as usize - 1] else {
                self.seen.writing = None;
                return Poll::Ready(Err(Fault::ReadOnly));
            };
            let new = encode_track(track, id1, id2, |_| 1, |s| &writing.image.data[offset(track, s)..][..256]);
            writing.made.push((track, FluxTrack::from_cells(&new)));
            return Poll::Pending;
        }
        let mut disk = disk.clone();
        let Some(Writing { image, made, .. }) = self.seen.writing.take() else { return Poll::Pending };
        if let Some(sectors) = &mut self.seen.disk {
            for (track, new) in made {
                sectors.from[track as usize - 1] = Some(new.flux.clone());
                disk.tracks[2 * (track as usize - 1)] = new;
            }
            sectors.image = image;
        }
        disk.dirty = true;
        self.core.insert_disk(8, Some(disk));
        Poll::Ready(Ok(()))
    }
}

impl Files for C64 {
    fn list(&mut self) -> Answer<Vec<Entry>> {
        self.sectors().map_ok(|image| files(image).iter().map(|(name, e)| file_entry(image, name, e)).collect())
    }

    fn entry(&mut self, name: &str) -> Answer<Entry> {
        self.sectors().map(|image| {
            let image = image?;
            let (name, e) = files(image).into_iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).ok_or(Fault::NotFound)?;
            Ok(file_entry(image, &name, &e))
        })
    }

    fn contents(&mut self, name: &str) -> Answer<Vec<u8>> {
        self.sectors().map(|image| image.and_then(|image| contents(image, &file(image, name)?)))
    }

    fn write(&mut self, name: &str, from: u64, data: &[u8]) -> Answer<()> {
        self.change(Asked::Write(name, from, data))
    }

    fn remove(&mut self, name: &str) -> Answer<()> {
        self.change(Asked::Remove(name))
    }

    fn rename(&mut self, from: &str, to: &str) -> Answer<()> {
        self.change(Asked::Rename(from, to))
    }

    fn room(&mut self) -> Answer<(u64, u64)> {
        self.sectors().map_ok(|image| (image.blocks_free() as u64 * 254, 664 * 254))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use badline_core::media::d64;

    #[test]
    fn tracks_are_read_as_badline_reads_them() {
        let file: Vec<u8> = (0..160_000u32).map(|i| (i.wrapping_mul(i) / 7) as u8).collect();
        let image = d64::build("TEST", b"LB", &[("ALL", &file)]).unwrap();
        let mut disk = Disk::from_image(&image).unwrap();
        // Some damage, also at the place where the track begins.
        for (track, from) in [(3, 0), (4, 1 << 20), (5, 77_777)] {
            disk.tracks[2 * (track - 1)].replace(from, from + 9000, &[from + 100, from + 5000]);
        }
        for track in 1..=35 {
            let flux = &disk.tracks[2 * (track as usize - 1)];
            let read = read_track(&flux.to_bits(0, false), track);
            assert!(read.sectors == d64::read_sectors(flux, track), "{track}");
            assert_eq!(read.format, Some((b'L', b'B')));
            assert_eq!(read.sectors.iter().all(Option::is_some), !(3..=5).contains(&track));
        }
    }
}
