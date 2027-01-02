//! What an image of a hard disk needs so that an old PC and its DOS take it: a table with places in cylinders, heads and sectors as the BIOS counts them, a program
//! in the first sector that starts the active partition, and FAT16.

use crate::{BLOCK, Block, Res, put};
use alloc::{string::String, vec, vec::Vec};

/// Sectors of a track, and with it where the first partition begins.
pub const TRACK: u64 = 63;
/// As many heads as the BIOS of Flyback's PC says to DOS, whatever the size. Of more than 1024 cylinders an old DOS only sees the first 1024: 504 MB.
const HEADS: u64 = 16;
pub const CYLINDER: u64 = HEADS * TRACK;
/// Sectors and heads as the first block of a volume has them.
pub(crate) const COUNTS: [u8; 4] = [TRACK as u8, 0, HEADS as u8, 0];
/// An entry of the table with this place says that only the numbers of blocks count.
pub(crate) const FAR: [u8; 3] = [0xFE, 0xFF, 0xFF];
/// Fewer clusters are FAT12, more need FAT32. A few from the edges, where not all programs count alike.
const CLUSTERS: core::ops::RangeInclusive<u32> = 4096..=65_500;
const ROOT: u32 = 512;

/// Starts the active partition: goes out of the way, looks for it, reads its first sector through the BIOS and goes there. Without one the BIOS looks elsewhere.
#[rustfmt::skip]
const START: &[u8] = &[
    0xFA, 0x31, 0xC0, 0x8E, 0xD0, 0xBC, 0x00, 0x7C, 0x8E, 0xD8, 0x8E, 0xC0, 0xFB, 0xFC, // cli; ss:sp = 0:7C00; ds, es = 0; sti; cld
    0xBE, 0x00, 0x7C, 0xBF, 0x00, 0x06, 0xB9, 0x00, 0x01, 0xF3, 0xA5,                   // 256 words from 7C00 to 0600
    0xEA, 0x1E, 0x06, 0x00, 0x00,                                                       // jmp 0:061E
    0xBE, 0xBE, 0x07, 0xB1, 0x04,                                                       // si = the table, four entries
    0x80, 0x3C, 0x80, 0x74, 0x09, 0x83, 0xC6, 0x10, 0xE2, 0xF6,                         // next: active? je found; si += 16; loop next
    0xCD, 0x18, 0xEB, 0xFE,                                                             // fail: int 18h; jmp $
    0x8B, 0x14, 0x8B, 0x4C, 0x02, 0xBB, 0x00, 0x7C, 0xB8, 0x01, 0x02, 0x56, 0xCD, 0x13, 0x5E, // found: dx, cx = its place; read one sector to 7C00
    0x72, 0xEB,                                                                         // jc fail
    0x81, 0x3E, 0xFE, 0x7D, 0x55, 0xAA, 0x75, 0xE3,                                     // no AA55 at its end: fail
    0xEA, 0x00, 0x7C, 0x00, 0x00,                                                       // jmp 0:7C00
];

/// In the first sector of a volume without a system: says so, and the BIOS goes on. `SYS` of DOS puts its own there.
#[rustfmt::skip]
const EMPTY: &[u8] = &[
    0x31, 0xC0, 0x8E, 0xD8, 0xFC, 0xBE, 0x58, 0x7C,                                     // ds = 0; si = the words
    0xAC, 0x08, 0xC0, 0x74, 0x09, 0xB4, 0x0E, 0xBB, 0x07, 0x00, 0xCD, 0x10, 0xEB, 0xF2, // each letter through the BIOS
    0xCD, 0x18,                                                                         // int 18h
];
const WORDS: &[u8] = b"\xEB\xFENo DOS on this disk yet: start from a floppy, then SYS C:\r\n\0";

/// A place as an entry of the table has it: head, sector, cylinder.
pub(crate) fn place(at: u64) -> [u8; 3] {
    let cylinder = at / CYLINDER;
    if cylinder > 1023 {
        return FAR;
    }
    [(at / TRACK % HEADS) as u8, (at % TRACK + 1) as u8 | (cylinder >> 2) as u8 & 0xC0, cylinder as u8]
}

/// Whether all of it is where an old DOS can go.
pub(crate) fn is_near(end: u64) -> bool {
    end <= 1024 * CYLINDER
}

/// The first block of an image without partitions.
pub(crate) fn blank(serial: u32) -> Block {
    let mut b = [0; BLOCK];
    put(&mut b, 0, START);
    put(&mut b, 440, &serial.to_le_bytes());
    put(&mut b, 510, &[0x55, 0xAA]);
    b
}

struct Shape {
    per: u32,
    table: u32,
}

fn shape(len: u32) -> Option<Shape> {
    // As DOS does it, but with smaller ones where it takes FAT12.
    [4, 8, 16, 32, 64, 2, 1].into_iter().find_map(|per| {
        // A little too long, never too short.
        let table = (len / per + 2).div_ceil(256);
        let clusters = len.checked_sub(1 + 2 * table + ROOT / 16)? / per;
        CLUSTERS.contains(&clusters).then_some(Shape { per, table })
    })
}

pub fn fits(len: u64) -> Res<()> {
    let is = u32::try_from(len).is_ok_and(|len| shape(len).is_some());
    if is { Ok(()) } else { Err(String::from("FAT16 takes 2200K to 2000M")) }
}

/// Blocks that have to be empty, and then what is written over them.
pub(crate) fn fat16(from: u32, len: u32, label: &str, serial: u32) -> Res<(u32, Vec<(u32, Vec<u8>)>)> {
    fits(len as u64)?;
    let Shape { per, table } = shape(len).ok_or("FAT16 can't have this size")?;
    let mut name = [b' '; 11];
    label.bytes().zip(&mut name).for_each(|(c, to)| *to = c);
    let mut b = vec![0; BLOCK];
    put(&mut b, 0, b"\xEB\x3C\x90MSDOS5.0");
    put(&mut b, 11, &[0, 2, per as u8, 1, 0, 2]);
    put(&mut b, 17, &(ROOT as u16).to_le_bytes());
    put(&mut b, 19, &u16::try_from(len).unwrap_or(0).to_le_bytes());
    b[21] = 0xF8;
    put(&mut b, 22, &(table as u16).to_le_bytes());
    put(&mut b, 24, &COUNTS);
    put(&mut b, 28, &from.to_le_bytes());
    put(&mut b, 32, &if len < 65_536 { 0 } else { len }.to_le_bytes());
    put(&mut b, 36, &[0x80, 0, 0x29]);
    put(&mut b, 39, &serial.to_le_bytes());
    put(&mut b, 43, &name);
    put(&mut b, 54, b"FAT16   ");
    put(&mut b, 62, EMPTY);
    put(&mut b, 62 + EMPTY.len(), WORDS);
    put(&mut b, 510, &[0x55, 0xAA]);
    let first = vec![0xF8, 0xFF, 0xFF, 0xFF];
    let mut root = name.to_vec();
    root.push(8);
    Ok((1 + 2 * table + ROOT / 16, vec![(0, b), (1, first.clone()), (1 + table, first), (1 + 2 * table, root)]))
}

/// What the table calls FAT16: DOS looks at it before it looks at the volume.
pub(crate) fn kind16(from: u64, len: u64) -> u8 {
    match from + len {
        end if !is_near(end) => 0x0E,
        _ if len < 65_536 => 4,
        _ => 6,
    }
}
