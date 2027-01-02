//! Images of the computers that Flyback emulates: disks of a C64, of an Amiga and of an old Mac. Only looked at. Those of a PC or an Atari ST have FAT, and a hard
//! disk's table is found by `Table`.

use crate::{Medium, Res, big, block, read, volume::Volume, words};
use alloc::{format, string::String, vec::Vec};

/// Partitions of an Amiga's hard disk, and blocks that are looked at for its first one.
const PARTITIONS: usize = 32;
const FIRST: u64 = 16;

/// A volume in an image, and what the computer calls its place: `DH0`; empty: all of it.
pub struct Found {
    pub place: String,
    pub from: u64,
    pub volume: Volume,
}

/// `size`: bytes, as a disk of a C64 may end in the middle of a block. Empty: it is none of these.
pub async fn look(m: &impl Medium, size: u64) -> Res<Vec<Found>> {
    let whole = |volume| Vec::from([Found { place: String::new(), from: 0, volume }]);
    if let Some(volume) = commodore(m, size).await? {
        return Ok(whole(volume));
    }
    for at in 0..FIRST.min(m.blocks()) {
        let b = block(m, at).await?;
        if b[..4] == *b"RDSK" && is_right(&b) {
            return rigid(m, &b).await;
        }
        if at == 0 && b[..3] == *b"DOS" && b[3] < 8 {
            return Ok(amiga(m, 0, m.blocks(), 1, 2).await?.map_or(Vec::new(), whole));
        }
        if at == 2 && b[..2] == *b"BD" {
            return Ok(whole(mac(&b, size)));
        }
    }
    Ok(Vec::new())
}

/// The letters of a C64 as those of everybody else.
fn petscii(b: u8) -> char {
    match b {
        0xA0 => '\0',
        0x20..=0x40 | 0x5B | 0x5D => b as char,
        0x41..=0x5A => b as char,
        0x61..=0x7A => (b - 0x20) as char,
        0xC1..=0xDA => (b - 0x80) as char,
        _ => '?',
    }
}

async fn commodore(m: &impl Medium, size: u64) -> Res<Option<Volume>> {
    // Blocks of 256 bytes, then one byte for the fault of each, if they are there.
    let (kind, blocks, head, name) = match size {
        174_848 | 175_531 => ("1541", 683, 357, 0x90),
        196_608 | 197_376 => ("1541, 40 tracks", 768, 357, 0x90),
        349_696 | 351_062 => ("1571", 1366, 357, 0x90),
        819_200 | 822_400 => ("1581", 3200, 1560, 4),
        _ => return Ok(None),
    };
    let sector = async |at: u64| -> Res<Vec<u8>> { Ok(block(m, at / 2).await?[at as usize % 2 * 256..][..256].to_vec()) };
    let b = sector(head).await?;
    // The track of its folder: a disk with a copy protection may have anything there.
    if b[0] != if blocks == 3200 { 40 } else { 18 } {
        // Disks of a Mac are as large as those of a 1581.
        if blocks == 3200 {
            return Ok(None);
        }
        return Ok(Some(Volume { kind, bytes: size, why: "its folder isn't where it should be".into(), ..Volume::default() }));
    }
    let free: u32 = match blocks {
        3200 => {
            let (a, c) = (sector(head + 1).await?, sector(head + 2).await?);
            // Not the track of the folder itself.
            a[16..].as_chunks::<6>().0.iter().take(39).chain(c[16..].as_chunks::<6>().0.iter().take(40)).map(|t| t[0].min(40) as u32).sum()
        }
        _ => {
            let one: u32 = b[4..].as_chunks::<4>().0.iter().take(35).enumerate().filter(|(i, _)| *i != 17).map(|(_, t)| t[0].min(21) as u32).sum();
            let two: u32 = if blocks == 1366 && b[3] & 0x80 != 0 { b[0xDD..].iter().take(35).enumerate().filter(|(i, _)| *i != 17).map(|(_, n)| (*n).min(21) as u32).sum() } else { 0 };
            one + two
        }
    };
    Ok(Some(Volume { kind, label: words(b[name..name + 16].iter().map(|b| petscii(*b))), bytes: size, cluster: 256, clusters: blocks, free: Some(free as u64 * 256), ..Volume::default() }))
}

/// All numbers of a block of AmigaDOS together are 0.
fn is_right(b: &[u8]) -> bool {
    b.as_chunks::<4>().0.iter().fold(0u32, |sum, w| sum.wrapping_add(u32::from_be_bytes(*w))) == 0
}

const fn dos(kind: u8) -> &'static str {
    match kind & 7 {
        0 => "Amiga OFS",
        1 => "Amiga FFS",
        2 | 4 => "Amiga OFS, international",
        3 | 5 => "Amiga FFS, international",
        _ => "Amiga, long names",
    }
}

/// `each`: blocks of 512 bytes in one of its own. `None`: nothing that it is sure of.
async fn amiga(m: &impl Medium, from: u64, len: u64, each: u64, reserved: u64) -> Res<Option<Volume>> {
    let first = block(m, from).await?;
    if first[..3] != *b"DOS" {
        return Ok(None);
    }
    let count = len / each;
    let mut v = Volume { kind: dos(first[3]), bytes: len * 512, cluster: each as u32 * 512, clusters: count.min(u32::MAX as u64) as u32, ..Volume::default() };
    // In the middle of it.
    let root = (reserved + count.saturating_sub(1)) / 2;
    if count < 8 || each > 16 {
        v.why = "numbers that make no sense".into();
        return Ok(Some(v));
    }
    let r = read(m, from + root * each, each).await?;
    let (size, end) = (r.len(), r.len());
    if big(&r, 0) != 2 || big(&r, end - 4) != 1 || !is_right(&r) {
        v.why = "without a root folder that could be read: another system's, or damaged".into();
        return Ok(Some(v));
    }
    let n = (r[end - 80] as usize).min(30);
    v.label = words(r[end - 79..][..n].iter().map(|b| *b as char));
    if big(&r, end - 200) != u32::MAX {
        v.why = "its map of what is free isn't finished".into();
        return Ok(Some(v));
    }
    // 25 blocks with maps, and a chain of more.
    let mut maps: Vec<u32> = (0..25).map(|i| big(&r, end - 196 + i * 4)).collect();
    let (mut more, per_map) = (big(&r, end - 96), (size as u64 - 4) * 8);
    let needed = (count - reserved).div_ceil(per_map) as usize;
    while maps.len() < needed && more != 0 && (more as u64) < count {
        let b = read(m, from + more as u64 * each, each).await?;
        maps.extend((0..size / 4 - 1).map(|i| big(&b, i * 4)));
        more = big(&b, end - 4);
    }
    let (mut free, mut left) = (0u64, count - reserved);
    for at in maps.into_iter().take(needed) {
        if at == 0 || at as u64 >= count {
            break;
        }
        let b = read(m, from + at as u64 * each, each).await?;
        if !is_right(&b) {
            break;
        }
        for i in 1..size / 4 {
            let n = left.min(32) as u32;
            free += (big(&b, i * 4) & if n == 32 { u32::MAX } else { (1 << n) - 1 }).count_ones() as u64;
            left -= n as u64;
        }
    }
    if left == 0 { v.free = Some(free * each * 512) } else { v.why = "its map of what is free is damaged".into() }
    Ok(Some(v))
}

/// A hard disk with a table of its own.
async fn rigid(m: &impl Medium, first: &[u8]) -> Res<Vec<Found>> {
    let (mut at, mut all) = (big(first, 28), Vec::new());
    while at != u32::MAX && all.len() < PARTITIONS && (at as u64) < m.blocks() {
        let b = block(m, at as u64).await?;
        if b[..4] != *b"PART" || !is_right(&b) {
            break;
        }
        let n = (b[36] as usize).min(31);
        let place = words(b[37..][..n].iter().map(|b| *b as char));
        // How a DosEnvec has them, each 4 bytes.
        let word = |i: usize| big(&b, 128 + i * 4) as u64;
        let (each, heads, per_track, reserved, low, high, kind) = (word(1) / 128 * word(4).max(1), word(3), word(5), word(6), word(9), word(10), word(16) as u32);
        let cylinder = heads.saturating_mul(per_track);
        let (from, len) = (low.saturating_mul(cylinder), (high + 1).saturating_sub(low).saturating_mul(cylinder));
        let volume = if len == 0 || from.checked_add(len).is_none_or(|end| end > m.blocks()) {
            Volume { bytes: len.saturating_mul(512), why: "it is larger than the disk".into(), ..Volume::default() }
        } else {
            match amiga(m, from, len, each.max(1), reserved.min(len)).await? {
                Some(v) => v,
                None => Volume { bytes: len * 512, kind: if kind.to_be_bytes()[..3] == *b"PFS" || kind.to_be_bytes()[..3] == *b"PDS" { "Amiga PFS" } else if kind.to_be_bytes()[..3] == *b"SFS" { "Amiga SFS" } else { "" }, ..Volume::default() },
            }
        };
        all.push(Found { place: if place.is_empty() { format!("{}", all.len() + 1) } else { place }, from, volume });
        at = big(&b, 16);
    }
    Ok(all)
}

fn mac(b: &[u8], size: u64) -> Volume {
    let short = |at: usize| u16::from_be_bytes([b[at], b[at + 1]]) as u32;
    let cluster = big(b, 20);
    let n = (b[36] as usize).min(27);
    // Of its letters only these are the same everywhere.
    let label = words(b[37..][..n].iter().map(|b| if b.is_ascii() { *b as char } else { '?' }));
    let (clusters, free) = (short(18), short(34));
    let is_right = cluster > 0 && cluster.is_multiple_of(512) && free <= clusters && clusters as u64 * cluster as u64 <= size;
    Volume { kind: "Mac HFS", label, bytes: size, cluster, clusters, free: is_right.then_some(free as u64 * cluster as u64), why: if is_right { String::new() } else { "numbers that make no sense".into() }, ..Volume::default() }
}
