//! What programs wrote to their disks, apart from the images, as a file.

use alloc::vec::Vec;

use luneo_beam_a500::floppy::{SECTORS, TRACK, TRACKS, Track, Written};
use luneo_beam_a500::medium::LONGEST;

use super::Disk;
use crate::sum;

const MAGIC: &[u8; 4] = b"LBAD";
/// Magic, size unpacked, sum of that.
const HEADER: usize = 16;
/// In the place of a turn: the track isn't one of 11 sectors.
const RAW: u16 = 0xFFFF;
/// The same, not of the usual length: how many bits it has comes first.
const BITS: u16 = 0xFFFE;

/// For each disk its sum, how many tracks, and these.
pub fn pack(disks: &[Disk], written: &[&Written]) -> Vec<u8> {
    let mut plain = Vec::new();
    for ((_, id), written) in disks.iter().zip(written) {
        plain.extend(id.to_le_bytes());
        plain.push(written.len() as u8);
        for (number, track) in *written {
            plain.push(*number);
            let (turn, data) = match track {
                Track::Sectors(turn, data) => (*turn, data),
                Track::Raw(data, bits) => (if *bits == 8 * TRACK { RAW } else { BITS }, data),
            };
            plain.extend(turn.to_le_bytes());
            if let Track::Raw(_, bits) = track && turn == BITS {
                plain.extend((*bits as u32).to_le_bytes());
            }
            plain.extend_from_slice(data);
        }
    }
    let mut out = Vec::from(MAGIC);
    out.extend((plain.len() as u32).to_le_bytes());
    out.extend(sum(&plain).to_le_bytes());
    out.extend(lz4_flex::block::compress(&plain));
    out
}

/// The same for the disks that there are now: more, or in another order. `None`: damaged, or none of them is meant.
pub fn unpack(disks: &[Disk], packed: &[u8]) -> Option<Vec<Written>> {
    let (header, packed) = packed.split_at_checked(HEADER)?;
    let size = u32::from_le_bytes(header[4..8].try_into().ok()?) as usize;
    // Every game has at most 255 disks; what isn't there can't be so large.
    if header[..4] != *MAGIC || size > packed.len().saturating_mul(256) || size > 255 * TRACKS * (LONGEST / 8 + 12) {
        return None;
    }
    let plain = lz4_flex::block::decompress(packed, size).ok()?;
    if header[8..] != sum(&plain).to_le_bytes() {
        return None;
    }
    let mut out = alloc::vec![Written::new(); disks.len()];
    let (mut rest, mut number, mut meant) = (&plain[..], 0, false);
    while let Some((head, more)) = rest.split_first_chunk::<9>() {
        rest = more;
        let mut written = Written::new();
        for _ in 0..head[8] {
            let (track, more) = rest.split_first_chunk::<3>()?;
            let turn = u16::from_le_bytes([track[1], track[2]]);
            let (bits, more) = if turn == BITS { more.split_first_chunk().map(|(n, more)| (u32::from_le_bytes(*n) as usize, more))? } else { (8 * TRACK, more) };
            let (data, more) = more.split_at_checked(if turn >= BITS { bits.div_ceil(8) } else { SECTORS })?;
            if track[0] as usize >= TRACKS {
                return None;
            }
            written.insert(track[0], if turn >= BITS { Track::raw(data, bits)? } else { Track::sectors(turn, data)? });
            rest = more;
        }
        // By its sum; two may be the same, then the place counts.
        let is = |i: &usize| disks.get(*i).is_some_and(|d| d.1.to_le_bytes() == head[..8]);
        if let Some(i) = Some(number).filter(is).or_else(|| (0..disks.len()).find(is)) {
            (out[i], meant) = (written, true);
        }
        number += 1;
    }
    (rest.is_empty() && meant).then_some(out)
}
