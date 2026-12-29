//! An empty disk.

use alloc::{vec, vec::Vec};

use luneo_beam_a500::DISK_SIZE;

const BLOCK: usize = 512;
const BLOCKS: usize = DISK_SIZE / BLOCK;
/// In the middle, where the head is near.
const ROOT: usize = BLOCKS / 2;
/// Which blocks are free.
const MAP: usize = ROOT + 1;

/// As it comes out of the box (`None`): programs find no file system on it and offer to format it. Or formatted, with the usual old file
/// system and this name, of which are taken 30 letters. It doesn't start by itself, as after the command `Format`.
pub fn blank_disk(name: Option<&str>) -> Vec<u8> {
    let mut disk = vec![0; DISK_SIZE];
    let Some(name) = name else { return disk };
    disk[..4].copy_from_slice(b"DOS\0");
    let mut set = |block: usize, at: usize, value: u32| disk[block * BLOCK + at..][..4].copy_from_slice(&value.to_be_bytes());
    // A header, 72 places for files, and the kind of a root. The dates are the first of all days.
    [(0, 2), (12, 72), (312, !0), (316, MAP as u32), (508, 1)].into_iter().for_each(|(at, value)| set(ROOT, at, value));
    // A bit for each block behind the first two, from the lowest one on; it is set if the block is free.
    let bits = BLOCKS - 2;
    (0..bits / 32).for_each(|i| set(MAP, 4 + 4 * i, !0));
    set(MAP, 4 + bits / 32 * 4, (1 << (bits % 32)) - 1);
    const { assert!((ROOT - 2) % 32 < 31, "both in one long word") };
    set(MAP, 4 + (ROOT - 2) / 32 * 4, !(3 << ((ROOT - 2) % 32)));
    // Latin letters are the same on the Amiga; these two separate the parts of a path.
    let name: Vec<u8> = name.chars().filter(|c| !c.is_control() && !":/".contains(*c)).filter_map(|c| u8::try_from(c).ok()).take(30).collect();
    let name = if name.is_empty() { b"Empty" } else { &name[..] };
    let at = ROOT * BLOCK + 432;
    disk[at] = name.len() as u8;
    disk[at + 1..][..name.len()].copy_from_slice(name);
    for (block, at) in [(ROOT, 20), (MAP, 0)] {
        let block = &mut disk[block * BLOCK..][..BLOCK];
        let sum = block.as_chunks::<4>().0.iter().fold(0u32, |s, l| s.wrapping_add(u32::from_be_bytes(*l)));
        block[at..at + 4].copy_from_slice(&sum.wrapping_neg().to_be_bytes());
    }
    disk
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_formatted_disk_is_whole() {
        assert!(blank_disk(None) == vec![0; DISK_SIZE]);
        let disk = blank_disk(Some("Sävegames: 1/2, and a name that is much too long"));
        let long = |block: usize, at: usize| u32::from_be_bytes(disk[block * BLOCK + at..][..4].try_into().unwrap());
        for block in [ROOT, MAP] {
            assert_eq!((0..128).fold(0u32, |s, i| s.wrapping_add(long(block, 4 * i))), 0);
        }
        // All but the boot blocks, the root and the map.
        assert_eq!((1..128).map(|i| long(MAP, 4 * i).count_ones() as usize).sum::<usize>(), BLOCKS - 4);
        assert_eq!(long(MAP, 4 + (ROOT - 2) / 32 * 4) >> ((ROOT - 2) % 32) & 3, 0);
        assert_eq!(&disk[ROOT * BLOCK + 432..][..32], b"\x1eS\xe4vegames 12, and a name that \0");
        assert_eq!(blank_disk(Some(":"))[ROOT * BLOCK + 432..][..6], *b"\x05Empty");
    }
}
