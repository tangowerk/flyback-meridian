//! What a game wrote to its disk, apart from the image: whole tracks as the head left them, so that also disks with a
//! format of their own keep it.

use alloc::{sync::Arc, vec::Vec};

use badline_core::media::{Disk, FluxTrack, HALF_TRACKS, REV};

use super::Disks;

const MAGIC: &[u8; 4] = b"LBD1";
/// Of several disks: how many, number and sum of the one in the drive, then for each its size and what a single one has.
const SEVERAL: &[u8; 4] = b"LBDS";
/// Magic, sum of the image, sum of the rest, size unpacked.
const HEADER: usize = 24;
/// More transitions than fit on a track even if all of it is written as densely as a drive can.
const MAX_FLUX: usize = 100_000;
const MAX_SIZE: usize = HALF_TRACKS * (12 + 4 * MAX_FLUX);

/// What the game wrote to all of its disks, of which `inside` is in the drive.
pub fn all_changes(disks: &Disks, inside: &Disk) -> Vec<u8> {
    let of = |i: usize| {
        let (image, id) = &disks.images[i];
        changes(image, if i == disks.inside { inside } else { disks.away[i].as_ref().unwrap_or(image) }, *id)
    };
    if disks.images.len() == 1 {
        return of(0);
    }
    let mut out = Vec::from(SEVERAL);
    out.extend([disks.images.len() as u32, disks.inside as u32].iter().flat_map(|n| n.to_le_bytes()));
    out.extend(disks.images[disks.inside].1.to_le_bytes());
    for i in 0..disks.images.len() {
        let one = of(i);
        out.extend((one.len() as u32).to_le_bytes());
        out.extend(one);
    }
    out
}

/// Puts them onto the disks, which are all as in their images. Those of a single disk are for the one that they name: the others may
/// have come later. `None` as for `apply`.
pub fn apply_all(disks: &mut Disks, changes: &[u8]) -> Option<()> {
    let id = |bytes: &[u8]| bytes.try_into().ok().map(u64::from_le_bytes);
    // By its sum, as there may be more disks now or in another order. Two may be the same.
    let find = |disks: &Disks, i: usize, id: u64| Some(i).filter(|i| disks.images.get(*i).is_some_and(|d| d.1 == id)).or_else(|| disks.images.iter().position(|d| d.1 == id));
    let put = |disks: &mut Disks, i: usize, one: &[u8]| {
        let id = id(one.get(8..16)?)?;
        let i = find(disks, i, id)?;
        let mut disk = disks.images[i].0.clone();
        apply(&mut disk, one, id)?;
        disks.away[i] = Some(disk);
        Some(i)
    };
    let Some(rest) = changes.strip_prefix(SEVERAL) else {
        disks.inside = put(disks, disks.inside, changes)?;
        return Some(());
    };
    let (count, rest) = rest.split_first_chunk::<4>()?;
    let (number, rest) = rest.split_first_chunk::<4>()?;
    let (sum, mut rest) = rest.split_at_checked(8)?;
    let inside = find(disks, u32::from_le_bytes(*number) as usize, id(sum)?)?;
    let mut i = 0;
    while let Some((size, more)) = rest.split_first_chunk::<4>() {
        let (one, more) = more.split_at_checked(u32::from_le_bytes(*size) as usize)?;
        put(disks, i, one)?;
        (i, rest) = (i + 1, more);
    }
    disks.inside = inside;
    (rest.is_empty() && i == u32::from_le_bytes(*count) as usize).then_some(())
}

/// The tracks of `disk` that differ from `image`, whose file has the sum `id`.
fn changes(image: &Disk, disk: &Disk, id: u64) -> Vec<u8> {
    let mut plain = Vec::new();
    for (i, (track, before)) in disk.tracks.iter().zip(&image.tracks).enumerate() {
        if Arc::ptr_eq(&track.flux, &before.flux) && track.cells == before.cells || track == before {
            continue;
        }
        for v in [i as u32, track.cells, track.flux.len() as u32] {
            plain.extend(v.to_le_bytes());
        }
        // Distances repeat, places don't: that packs better.
        let mut last = 0;
        for &at in track.flux.iter() {
            plain.extend((at - last).to_le_bytes());
            last = at;
        }
    }
    let mut out = Vec::from(MAGIC);
    out.extend((plain.len() as u32).to_le_bytes());
    out.extend(id.to_le_bytes());
    out.extend(crate::sum(&plain).to_le_bytes());
    out.extend(lz4_flex::block::compress(&plain));
    out
}

/// Puts `changes` onto a fresh `disk`. `None`: they are damaged or for another image; the disk may have some of them then.
fn apply(disk: &mut Disk, changes: &[u8], id: u64) -> Option<()> {
    let (header, packed) = changes.split_at_checked(HEADER)?;
    let size = u32::from_le_bytes(header[4..8].try_into().ok()?) as usize;
    // What isn't there can't be so large.
    if header[..4] != *MAGIC || header[8..16] != id.to_le_bytes() || size > MAX_SIZE || size > packed.len().saturating_mul(256) {
        return None;
    }
    let plain = lz4_flex::block::decompress(packed, size).ok()?;
    if header[16..24] != crate::sum(&plain).to_le_bytes() {
        return None;
    }
    let mut words = plain.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w));
    while let Some(i) = words.next() {
        let (cells, count) = (words.next()?, words.next()? as usize);
        let mut at = 0u32;
        let flux: Vec<u32> = words.by_ref().take(count).map(|d| { at = at.wrapping_add(d); at }).collect();
        if flux.len() != count || !flux.is_sorted_by(|a, b| a < b) || flux.last().is_some_and(|l| *l >= REV) {
            return None;
        }
        *disk.tracks.get_mut(i as usize)? = FluxTrack { flux: Arc::new(flux), cells };
    }
    Some(())
}
