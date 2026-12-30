//! What is on a medium: its partitions (MBR, GPT, or none at all) and the file systems in them.

use crate::fat::{self, Fat, long};
use crate::{Disk, Error, Part, pause};
use alloc::{boxed::Box, format, rc::Rc, string::{String, ToString}, vec::Vec};
use core::pin::Pin;
use luneo_beam_files::exfat;
use core::task::{Context, Poll, Waker};

type Block = [u8; 512];

/// Partitions of one medium, and links from one logical partition to the next.
const PARTITIONS: usize = 32;
const ENTRIES: u32 = 256;
/// Blocks of the root folder that are looked at for the name.
const NAMES: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    from: u64,
    len: u64,
}

impl Place {
    fn end(&self) -> u64 {
        self.from.saturating_add(self.len)
    }
}

pub enum What {
    /// It can be used.
    Files(Part),
    /// Why it can't.
    No(String),
}

pub struct Volume {
    /// As it is on the medium; empty: it has none.
    pub label: String,
    /// "FAT32", "exFAT"
    pub kind: &'static str,
    pub serial: u32,
    pub blocks: u64,
    pub what: What,
    /// Why nothing may be written there, if so.
    pub locked: Option<&'static str>,
}

/// Looks at a medium, a little in every turn.
pub struct Look {
    pub disk: Rc<Disk>,
    flow: Pin<Box<dyn Future<Output = Result<Vec<Volume>, Error>>>>,
}

impl Look {
    pub fn new(disk: Rc<Disk>) -> Self {
        Self { flow: Box::pin(volumes(disk.clone())), disk }
    }

    /// Not again after an answer.
    pub fn poll(&mut self) -> Poll<Result<Vec<Volume>, Error>> {
        self.flow.as_mut().poll(&mut Context::from_waker(Waker::noop()))
    }
}

/// `None`: this block can't be read.
async fn read(disk: &Disk, at: u64) -> Result<Option<Block>, Error> {
    loop {
        match disk.is_there(at) {
            Ok(true) => break,
            Ok(false) => pause().await,
            Err(Error::Read) => return Ok(None),
            Err(why) => return Err(why),
        }
    }
    let mut block = [0; 512];
    disk.mark(at);
    Ok(disk.read(at, &mut block)?.then_some(block))
}

fn quad(b: &[u8], at: usize) -> u64 {
    long(b, at) as u64 | (long(b, at + 4) as u64) << 32
}

fn crc(data: impl Iterator<Item = u8>) -> u32 {
    !data.fold(!0u32, |crc, b| (0..8).fold(crc ^ b as u32, |crc, _| crc >> 1 ^ 0xEDB8_8320 & (crc & 1).wrapping_neg()))
}

/// The partitions, and whether their table is beyond doubt.
struct Table {
    places: Vec<Place>,
    doubt: Option<&'static str>,
}

async fn gpt(disk: &Disk) -> Result<Option<Table>, Error> {
    for (at, doubt) in [(1, None), (disk.about.blocks - 1, Some("its first partition table is damaged"))] {
        let Some(head) = read(disk, at).await? else { continue };
        let size = long(&head, 12) as usize;
        if head[..8] != *b"EFI PART" || !(92..=512).contains(&size) || quad(&head, 24) != at {
            continue;
        }
        if crc(head[..size].iter().enumerate().map(|(i, b)| if (16..20).contains(&i) { 0 } else { *b })) != long(&head, 16) {
            continue;
        }
        let (first, count, each) = (quad(&head, 72), long(&head, 80), long(&head, 84));
        if !(1..=ENTRIES).contains(&count) || each != 128 {
            continue;
        }
        let mut entries = Vec::new();
        for i in 0..count.div_ceil(4) as u64 {
            let Some(block) = read(disk, first.saturating_add(i)).await? else { break };
            entries.extend_from_slice(&block);
        }
        entries.truncate((count * 128) as usize);
        if entries.len() != (count * 128) as usize || crc(entries.iter().copied()) != long(&head, 88) {
            continue;
        }
        let used = entries.as_chunks::<128>().0.iter().filter(|e| e[..16] != [0; 16]);
        let places = used.filter_map(|e| Some(Place { from: quad(e, 32), len: quad(e, 40).checked_sub(quad(e, 32))?.checked_add(1)? }));
        return Ok(Some(Table { places: places.take(PARTITIONS).collect(), doubt }));
    }
    Ok(None)
}

async fn mbr(disk: &Disk, first: &Block) -> Result<Table, Error> {
    let entry = |b: &Block, i: usize| {
        let e = &b[446 + i * 16..][..16];
        (e[4], long(e, 8) as u64, long(e, 12) as u64)
    };
    let (mut places, mut doubt) = (Vec::new(), None);
    for (kind, from, len) in (0..4).map(|i| entry(first, i)) {
        match kind {
            _ if len == 0 || kind == 0 => {}
            // A chain of tables, each with one partition and the way to the next.
            0x05 | 0x0F | 0x85 => {
                let mut at = from;
                for _ in 0..PARTITIONS {
                    let Some(b) = read(disk, at).await?.filter(|b| at != 0 && b[510..] == [0x55, 0xAA]) else {
                        doubt = Some("its partition table is damaged");
                        break;
                    };
                    let ((kind, inside, len), (more, next, _)) = (entry(&b, 0), entry(&b, 1));
                    if kind != 0 && len > 0 {
                        places.push(Place { from: at + inside, len });
                    }
                    if !matches!(more, 0x05 | 0x0F | 0x85) || next == 0 {
                        break;
                    }
                    at = from + next;
                }
            }
            _ => places.push(Place { from, len }),
        }
    }
    places.truncate(PARTITIONS);
    Ok(Table { places, doubt })
}

/// What it is if it isn't FAT. `Ok(None)`: nobody knows.
async fn other(disk: &Disk, place: Place, first: &Block) -> Result<Option<&'static str>, Error> {
    let name = |at: usize, text: &[u8]| first[at..].starts_with(text);
    let known = [(3, &b"NTFS    "[..], "NTFS"), (32, b"NXSB", "APFS"), (0, b"LUKS", "LUKS"), (3, b"-FVE-FS-", "BitLocker"), (0, b"XFSB", "XFS")];
    if let Some((.., kind)) = known.iter().find(|(at, text, _)| name(*at, text)) {
        return Ok(Some(kind));
    }
    if place.len > 3
        && let Some(b) = read(disk, place.from + 2).await?
    {
        if b[56..58] == [0x53, 0xEF] {
            return Ok(Some("ext4"));
        }
        if matches!(&b[..2], b"H+" | b"HX") {
            return Ok(Some("HFS+"));
        }
    }
    if place.len > 129
        && let Some(b) = read(disk, place.from + 128).await?
        && b[64..72] == *b"_BHRfS_M"
    {
        return Ok(Some("Btrfs"));
    }
    if place.len > 65
        && let Some(b) = read(disk, place.from + 64).await?
        && b[1..6] == *b"CD001"
    {
        return Ok(Some("ISO 9660"));
    }
    Ok(None)
}

fn label(bytes: &[u8]) -> String {
    let text: String = bytes.iter().map(|b| if b.is_ascii() { *b as char } else { '\u{FFFD}' }).collect();
    let text = text.trim_matches([' ', '\0']);
    if text == "NO NAME" { String::new() } else { text.to_string() }
}

/// The name in the root folder counts, the other one may be old.
async fn name(disk: &Disk, place: Place, fat: &Fat, first: &Block) -> Result<String, Error> {
    'blocks: for i in 0..fat.root.1.min(NAMES) {
        let Some(block) = read(disk, place.from + (fat.root.0 + i) as u64).await? else { break };
        for e in block.as_chunks::<32>().0 {
            match (e[0], e[11] & 0x3F) {
                (0, _) => break 'blocks,
                (0xE5, _) | (_, 0x0F) => {}
                (_, kind) if kind & 0x18 == 0x08 => return Ok(label(&e[..11])),
                _ => {}
            }
        }
    }
    let at = if fat.fat32 { 71 } else { 43 };
    Ok(label(&first[at..at + 11]))
}

/// exFAT has a sum over its first blocks and says itself whether somebody was in the middle of a change. What else is damaged shows when it is used.
async fn ex_volume(disk: &Rc<Disk>, place: Place, about: exfat::About, mut locked: Option<&'static str>) -> Result<Volume, Error> {
    let (mut sum, mut is_right) = (0, false);
    for i in 0..12 {
        let Some(b) = read(disk, place.from + i).await? else { break };
        match i {
            11 => is_right = b.as_chunks::<4>().0.iter().all(|s| u32::from_le_bytes(*s) == sum),
            _ => sum = exfat::sum(sum, &b, i as usize),
        }
    }
    if !is_right {
        locked = locked.or(Some("its first blocks are damaged"));
    }
    if read(disk, place.from + about.blocks as u64 - 1).await?.is_none() {
        locked = locked.or(Some("its end can't be read"));
    }
    if disk.about.protected {
        locked = Some("write protected");
    }
    let mut label = String::new();
    'blocks: for i in 0..about.per_cluster.min(NAMES) {
        let Some(block) = read(disk, place.from + (about.root + i) as u64).await? else { break };
        for e in block.as_chunks::<32>().0 {
            match e[0] {
                0 => break 'blocks,
                0x83 => {
                    let letters = e[2..24].as_chunks::<2>().0[..e[1].min(11) as usize].iter().map(|b| u16::from_le_bytes(*b));
                    label = char::decode_utf16(letters).map(|c| c.unwrap_or('\u{FFFD}')).collect::<String>().trim().to_string();
                    break 'blocks;
                }
                _ => {}
            }
        }
    }
    let part = Part::new(disk.clone(), place.from, about.blocks, locked.is_none());
    Ok(Volume { label, kind: "exFAT", serial: about.serial, blocks: about.blocks as u64, what: What::Files(part), locked })
}

async fn volume(disk: &Rc<Disk>, place: Place, mut locked: Option<&'static str>) -> Result<Volume, Error> {
    let no = |kind, why: String| Volume { label: String::new(), kind, serial: 0, blocks: place.len, what: What::No(why), locked: None };
    if place.from.checked_add(place.len).is_none_or(|end| end > disk.about.blocks) || place.len == 0 {
        return Ok(no("", "a partition that is larger than the medium".into()));
    }
    let Some(first) = read(disk, place.from).await? else { return Ok(no("", "its first block can't be read".into())) };
    if let Some(found) = exfat::read(&first, place.len) {
        return match found {
            Ok(about) => ex_volume(disk, place, about, locked).await,
            Err(why) => Ok(no("exFAT", why)),
        };
    }
    let fat = match fat::read(&first, u32::try_from(place.len).unwrap_or(u32::MAX - 1)) {
        Some(Ok(fat)) => fat,
        Some(Err(why)) => return Ok(no("FAT", why)),
        None => {
            return Ok(match other(disk, place, &first).await? {
                Some(kind) => no(kind, format!("{kind}: can't be read yet")),
                None => no("", "no file system that is known here".into()),
            });
        }
    };
    // Whoever writes must be sure of what is there.
    for table in fat.tables.into_iter().flatten() {
        match read(disk, place.from + table as u64).await? {
            Some(b) if fat.fits(&b) => {}
            _ => locked = locked.or(Some("the beginning of its tables is damaged")),
        }
    }
    // Sticks that claim more than they have, and partitions that were cut off.
    if read(disk, place.from + fat.blocks as u64 - 1).await?.is_none() {
        locked = locked.or(Some("its end can't be read"));
    }
    if disk.about.protected {
        locked = Some("write protected");
    }
    let label = name(disk, place, &fat, &first).await?;
    let part = Part::new(disk.clone(), place.from, fat.blocks, locked.is_none());
    Ok(Volume { label, kind: fat.kind(), serial: fat.serial, blocks: fat.blocks as u64, what: What::Files(part), locked })
}

async fn volumes(disk: Rc<Disk>) -> Result<Vec<Volume>, Error> {
    let all = Place { from: 0, len: disk.about.blocks };
    let Some(first) = read(&disk, 0).await? else {
        return Ok(Vec::from([volume(&disk, all, None).await?]));
    };
    let is_table = first[510..] == [0x55, 0xAA] && (0..4).all(|i| matches!(first[446 + i * 16], 0 | 0x80)) && (0..4).any(|i| first[446 + i * 16 + 4] != 0);
    // Without partitions the first block is that of the file system. Its program may look like a table, so it is asked first.
    let is_fat = matches!(fat::read(&first, u32::try_from(all.len).unwrap_or(u32::MAX - 1)), Some(Ok(_))) || matches!(exfat::read(&first, all.len), Some(Ok(_)));
    if is_fat || !is_table {
        return Ok(Vec::from([volume(&disk, all, None).await?]));
    }
    let has_gpt = (0..4).any(|i| first[446 + i * 16 + 4] == 0xEE);
    let Table { places, doubt } = match if has_gpt { gpt(&disk).await? } else { None } {
        Some(table) => table,
        None if has_gpt => {
            let mut one = volume(&disk, Place { from: 0, len: 0 }, None).await?;
            (one.blocks, one.what) = (all.len, What::No("its partition table is damaged".into()));
            return Ok(Vec::from([one]));
        }
        None => mbr(&disk, &first).await?,
    };
    let mut found = Vec::new();
    for (i, place) in places.iter().enumerate() {
        let overlaps = places.iter().enumerate().any(|(j, other)| i != j && place.from < other.end() && other.from < place.end());
        let doubt = if overlaps || place.from == 0 { Some("its partitions overlap") } else { doubt };
        found.push(volume(&disk, *place, doubt).await?);
    }
    Ok(found)
}
