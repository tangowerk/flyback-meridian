//! What is on a disk, down to its blocks: tables of partitions, file systems, and the images of emulated computers, for `part`. It reads, checks and changes.
//!
//! Whoever uses it brings a [`Medium`]: a disk that is plugged in, or a file with an image. Nothing here trusts what it reads: numbers are checked before they
//! are used, loops end, and what would need too much memory is refused.
//!
//! Changes never go through a moment in which something is lost when the power goes: see `change` and `resize`.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod amiga;
pub mod areas;
pub mod bits;
pub mod change;
pub mod check;
pub mod dos;
pub mod exfat;
pub mod fat;
pub mod image;
pub mod resize;
pub mod table;
pub mod tree;
pub mod volume;

pub use areas::Areas;
pub use bits::Bits;
pub use table::{Part, Sort, Table};
pub use volume::{Shape, Volume};

use alloc::{string::String, vec::Vec};
use core::future::Future;

pub const BLOCK: usize = 512;
/// Blocks that are read or written at once, at most.
pub const MOST: u32 = 256;

pub type Res<T> = Result<T, String>;
pub type Block = [u8; BLOCK];
/// Where, and what is written there.
pub(crate) type Writes = Vec<(u32, Vec<u8>)>;

/// Blocks of 512 bytes. A fault is words for a person.
pub trait Medium {
    fn blocks(&self) -> u64;
    /// The image of a hard disk, for an emulated computer: a PC's partitions begin and end at cylinders then, as an old DOS wants it, see `dos`.
    fn is_image(&self) -> bool {
        false
    }
    /// `count` of them, 1 to `MOST`.
    fn read(&self, at: u64, count: u32) -> impl Future<Output = Res<Vec<u8>>>;
    /// Whole blocks, at most `MOST`.
    fn write(&self, at: u64, data: Vec<u8>) -> impl Future<Output = Res<()>>;
    /// All that was written is there for good, before anything that is written after.
    fn store(&self) -> impl Future<Output = Res<()>>;
}

/// So many blocks in one piece.
pub async fn read(m: &impl Medium, at: u64, count: u64) -> Res<Vec<u8>> {
    if at.checked_add(count).is_none_or(|end| end > m.blocks()) {
        return Err("it points behind its end".into());
    }
    let mut all = Vec::with_capacity(count as usize * BLOCK);
    let mut done = 0;
    while done < count {
        let n = (count - done).min(MOST as u64) as u32;
        let some = m.read(at + done, n).await?;
        if some.len() != n as usize * BLOCK {
            return Err("it gives less than it has".into());
        }
        all.extend(some);
        done += n as u64;
    }
    Ok(all)
}

pub async fn block(m: &impl Medium, at: u64) -> Res<Block> {
    read(m, at, 1).await?.try_into().map_err(|_| "it gives less than it has".into())
}

/// Whole blocks, as many as there are.
pub async fn write(m: &impl Medium, at: u64, data: &[u8]) -> Res<()> {
    for (piece, i) in data.chunks(MOST as usize * BLOCK).zip(0..) {
        m.write(at + i * MOST as u64, piece.to_vec()).await?;
    }
    Ok(())
}

/// Nothing at its beginning says any more what was on it: some file systems have their first block as far inside as 64 KB.
pub(crate) async fn wipe(m: &impl Medium) -> Res<()> {
    m.write(0, alloc::vec![0; m.blocks().min(MOST as u64) as usize * BLOCK]).await?;
    m.store().await
}

pub fn short(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as u32)
}

pub fn long(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

pub fn quad(b: &[u8], at: usize) -> u64 {
    long(b, at) as u64 | (long(b, at + 4) as u64) << 32
}

/// The other way round, as a 68000 has it.
pub fn big(b: &[u8], at: usize) -> u32 {
    long(b, at).swap_bytes()
}

pub(crate) fn put(b: &mut [u8], at: usize, value: &[u8]) {
    b[at..at + value.len()].copy_from_slice(value);
}

pub(crate) fn crc(before: u32, data: &[u8]) -> u32 {
    !data.iter().fold(!before, |crc, b| (0..8).fold(crc ^ *b as u32, |crc, _| crc >> 1 ^ 0xEDB8_8320 & (crc & 1).wrapping_neg()))
}

/// A name from a disk, for a person: nothing that a screen could misunderstand.
pub(crate) fn words(bytes: impl IntoIterator<Item = char>) -> String {
    let text: String = bytes.into_iter().take_while(|c| *c != '\0').map(|c| if c.is_control() { ' ' } else { c }).collect();
    text.trim().into()
}
