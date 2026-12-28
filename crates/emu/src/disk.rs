//! What a game wrote to its disk, apart from the image: whole tracks as the head left them, so that also disks with a
//! format of their own keep it.

use alloc::{sync::Arc, vec::Vec};

use badline_core::media::{Disk, FluxTrack, HALF_TRACKS, REV};

const MAGIC: &[u8; 4] = b"LBD1";
/// Magic, sum of the image, sum of the rest, size unpacked.
const HEADER: usize = 24;
/// More transitions than fit on a track even if all of it is written as densely as a drive can.
const MAX_FLUX: usize = 100_000;
const MAX_SIZE: usize = HALF_TRACKS * (12 + 4 * MAX_FLUX);

/// The tracks of `disk` that differ from `image`, whose file has the sum `id`.
pub fn changes(image: &Disk, disk: &Disk, id: u64) -> Vec<u8> {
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
pub fn apply(disk: &mut Disk, changes: &[u8], id: u64) -> Option<()> {
    let (header, packed) = changes.split_at_checked(HEADER)?;
    let size = u32::from_le_bytes(header[4..8].try_into().ok()?) as usize;
    if header[..4] != *MAGIC || header[8..16] != id.to_le_bytes() || size > MAX_SIZE {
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
