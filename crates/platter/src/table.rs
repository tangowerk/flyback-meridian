//! Tables of partitions: MBR with its chain of logical ones, GPT with both copies, or none at all.
//!
//! Only an MBR is changed here, and of it only the four places in block 0. That is one block, and a disk has it as it was or as it is to be, whenever the power
//! goes. So whatever a change has to write elsewhere is written and stored first.

use crate::{Block, Medium, Res, block, crc, exfat, fat, long, put, quad, read, words};
use alloc::{format, string::String, vec::Vec};

/// Partitions of one disk, and links from one logical partition to the next.
const PARTITIONS: usize = 64;
const ENTRIES: u32 = 256;
/// 4 MB: partitions begin at such a place, as flash memory wants it.
pub const ALIGN: u64 = 8192;
/// At the end, where the second copy of a GPT would be.
const END: u64 = 34;
/// What a partition is called while it is changed: nobody takes that for a file system. See `resize`.
pub const CUT: u8 = 0x7F;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    /// One file system has all of the disk.
    None,
    Mbr,
    Gpt,
    /// Nothing that is known: a new disk, or one of another computer.
    Empty,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    /// As Linux counts them: 1 to 4 in the table, logical ones from 5 on. 0: all of the disk.
    pub number: u32,
    pub from: u64,
    pub len: u64,
    /// What the table says that it is; 0 with a GPT.
    pub kind: u8,
    /// What a GPT calls it.
    pub name: String,
    pub starts: bool,
}

impl Part {
    pub fn end(&self) -> u64 {
        self.from.saturating_add(self.len)
    }
}

#[derive(Clone, Debug)]
pub struct Table {
    pub sort: Sort,
    /// In the order of their places on the disk.
    pub parts: Vec<Part>,
    pub doubt: Option<&'static str>,
    pub blocks: u64,
    /// Where the chain of logical ones is, if there is one.
    pub extended: Option<(u64, u64)>,
    pub(crate) first: Block,
}

impl Table {
    pub async fn of(m: &impl Medium) -> Res<Self> {
        let blocks = m.blocks();
        let first = block(m, 0).await?;
        let whole = Part { from: 0, len: blocks, ..Part::default() };
        let mut table = Self { sort: Sort::Empty, parts: Vec::new(), doubt: None, blocks, extended: None, first };
        // Its program may look like a table, so the file system is asked first.
        if matches!(fat::Fat::read(&first, blocks), Some(Ok(_))) || matches!(exfat::Exfat::read(&first, blocks), Some(Ok(_))) {
            (table.sort, table.parts) = (Sort::None, [whole].into());
            return Ok(table);
        }
        let kinds = (0..4).map(|i| first[450 + i * 16]);
        let is_table = first[510..] == [0x55, 0xAA] && (0..4).all(|i| matches!(first[446 + i * 16], 0 | 0x80));
        if !is_table {
            return Ok(table);
        }
        if kinds.clone().any(|k| k == 0xEE) {
            table.sort = Sort::Gpt;
            if !table.gpt(m).await? {
                table.doubt = Some("its table of partitions is damaged");
            }
        } else {
            table.sort = Sort::Mbr;
            table.mbr(m).await?;
        }
        if table.parts.iter().any(|p| p.kind == CUT && p.number <= 4 && table.sort == Sort::Mbr) {
            // Its entry says where the journal is, and not where the partition is.
            table.doubt = Some("a change was cut off: part finish goes on with it");
            return Ok(table);
        }
        table.parts.sort_by_key(|p| p.from);
        if table.parts.windows(2).any(|p| p[1].from < p[0].end()) || table.parts.iter().any(|p| p.from == 0) {
            table.doubt = Some("its partitions overlap");
        } else if table.parts.iter().any(|p| p.from.checked_add(p.len).is_none_or(|end| end > blocks)) {
            table.doubt = Some("a partition is larger than the disk");
        }
        Ok(table)
    }

    fn entry(b: &Block, i: usize) -> (u8, u64, u64) {
        let at = 446 + i * 16;
        (b[at + 4], long(b, at + 8) as u64, long(b, at + 12) as u64)
    }

    async fn mbr(&mut self, m: &impl Medium) -> Res<()> {
        let mut next = 5;
        for i in 0..4 {
            let (kind, from, len) = Self::entry(&self.first, i);
            if kind == 0 || len == 0 {
                continue;
            }
            if !matches!(kind, 0x05 | 0x0F | 0x85) {
                self.parts.push(Part { number: i as u32 + 1, from, len, kind, starts: self.first[446 + i * 16] == 0x80, ..Part::default() });
                continue;
            }
            self.extended = Some((from, len));
            let mut at = from;
            for _ in 0..PARTITIONS {
                let b = if at == 0 || at >= self.blocks { None } else { block(m, at).await.ok() };
                let Some(b) = b.filter(|b| b[510..] == [0x55, 0xAA]) else {
                    self.doubt = Some("its chain of partitions is damaged");
                    break;
                };
                let ((kind, inside, len), (more, to, _)) = (Self::entry(&b, 0), Self::entry(&b, 1));
                if kind != 0 && len > 0 {
                    self.parts.push(Part { number: next, from: at + inside, len, kind, ..Part::default() });
                }
                next += 1;
                if !matches!(more, 0x05 | 0x0F | 0x85) || to == 0 {
                    break;
                }
                at = from + to;
            }
        }
        Ok(())
    }

    /// Whether one of its copies is whole.
    async fn gpt(&mut self, m: &impl Medium) -> Res<bool> {
        for (at, doubt) in [(1, None), (self.blocks - 1, Some("its first table is damaged"))] {
            let Ok(head) = block(m, at).await else { continue };
            let size = long(&head, 12) as usize;
            if head[..8] != *b"EFI PART" || !(92..=512).contains(&size) || quad(&head, 24) != at {
                continue;
            }
            let mut plain = head;
            plain[16..20].fill(0);
            let (first, count, each) = (quad(&head, 72), long(&head, 80), long(&head, 84));
            if crc(0, &plain[..size]) != long(&head, 16) || !(1..=ENTRIES).contains(&count) || each != 128 {
                continue;
            }
            let Ok(mut entries) = read(m, first, count.div_ceil(4) as u64).await else { continue };
            entries.truncate(count as usize * 128);
            if crc(0, &entries) != long(&head, 88) {
                continue;
            }
            for (e, number) in entries.as_chunks::<128>().0.iter().zip(1..).filter(|(e, _)| e[..16] != [0; 16]) {
                let (from, last) = (quad(e, 32), quad(e, 40));
                let letters = e[56..].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c));
                let name = words(char::decode_utf16(letters).map(|c| c.unwrap_or('\u{FFFD}')));
                let Some(len) = last.checked_sub(from).and_then(|n| n.checked_add(1)) else { continue };
                if self.parts.len() < PARTITIONS {
                    self.parts.push(Part { number, from, len, kind: 0, name, starts: quad(e, 48) & 4 != 0 });
                }
            }
            self.doubt = doubt;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn find(&self, number: u32) -> Option<&Part> {
        self.parts.iter().find(|p| p.number == number)
    }

    /// Where nothing is, aligned, and worth it: from and length.
    pub fn gaps(&self) -> Vec<(u64, u64)> {
        if !matches!(self.sort, Sort::Mbr | Sort::Gpt) {
            return Vec::new();
        }
        let mut taken: Vec<(u64, u64)> = self.parts.iter().map(|p| (p.from, p.end())).chain(self.extended.map(|(from, len)| (from, from + len))).collect();
        let end = self.blocks.saturating_sub(END).min(if self.sort == Sort::Mbr { u32::MAX as u64 } else { u64::MAX });
        taken.push((end, end));
        taken.sort();
        let (mut at, mut all) = (ALIGN, Vec::new());
        for (from, to) in taken {
            let len = (from.min(end) / ALIGN * ALIGN).saturating_sub(at);
            if len >= ALIGN {
                all.push((at, len));
            }
            at = at.max(to.next_multiple_of(ALIGN));
        }
        all
    }

    /// How far this one could go on behind its end.
    pub fn reach(&self, part: &Part) -> u64 {
        let end = self.blocks.saturating_sub(END).min(u32::MAX as u64) / ALIGN * ALIGN;
        let next = self.parts.iter().map(|p| p.from).chain(self.extended.map(|e| e.0)).filter(|from| *from >= part.end()).min();
        next.unwrap_or(end).max(part.end()) - part.from
    }

    /// Why nothing of it can be changed, if so.
    pub fn may_change(&self) -> Res<()> {
        match (self.sort, self.doubt) {
            (_, Some(why)) => Err(format!("{why}: it stays as it is")),
            (Sort::Mbr, _) => Ok(()),
            (Sort::Gpt, _) => Err("its table is a GPT, which can only be read here. format makes the whole disk new, with an MBR".into()),
            (Sort::None, _) => Err("it has no table: one file system has all of the disk".into()),
            (Sort::Empty, _) => Err("there is no table on it: format makes the whole disk new".into()),
        }
    }

    /// The entry as it stands there.
    pub(crate) fn raw(&self, number: u32) -> [u8; 16] {
        let mut e = [0; 16];
        e.copy_from_slice(&self.first[430 + number.clamp(1, 4) as usize * 16..][..16]);
        e
    }

    /// Block 0 with these bytes as this entry, whatever they say. For `resize`, which knows what it does.
    pub(crate) fn with_raw(&self, number: u32, entry: &[u8; 16]) -> Block {
        let mut b = self.first;
        put(&mut b, 430 + number.clamp(1, 4) as usize * 16, entry);
        b
    }

    /// Block 0 with another entry at this number, `None`: with none.
    pub fn with(&self, number: u32, new: Option<&Part>) -> Res<Block> {
        self.may_change()?;
        let i = number.checked_sub(1).filter(|i| *i < 4).ok_or("one of the logical partitions: these can only be read here")? as usize;
        let at = 446 + i * 16;
        let mut b = self.first;
        let was = b[at];
        b[at..at + 16].fill(0);
        if let Some(p) = new {
            let (from, len) = (u32::try_from(p.from).ok(), u32::try_from(p.len).ok());
            let (Some(from), Some(len)) = (from, len) else { return Err("an MBR only knows the first 2 TB".into()) };
            // Places in cylinders and heads, which nobody has used for decades, say that they can't tell.
            put(&mut b, at, &[if p.starts { was | 0x80 } else { 0 }, 0xFE, 0xFF, 0xFF, p.kind, 0xFE, 0xFF, 0xFF]);
            put(&mut b, at + 8, &from.to_le_bytes());
            put(&mut b, at + 12, &len.to_le_bytes());
        }
        Ok(b)
    }

    /// The first number in the table that is free.
    pub fn free(&self) -> Option<u32> {
        (0..4).find(|i| self.first[450 + i * 16] == 0 || long(&self.first, 458 + i * 16) == 0).map(|i| i as u32 + 1)
    }
}

/// What an image that begins like this is, for an entry of a table: the kind of its file system, 0 for one that isn't known. `None`: it is a whole disk, with a table of
/// its own.
pub fn looks(first: &Block, blocks: u64) -> Option<u8> {
    match (exfat::Exfat::read(first, blocks), fat::Fat::read(first, blocks)) {
        (Some(Ok(_)), _) => return Some(7),
        (_, Some(Ok(f))) => return Some(match f.bits { 12 => 1, 16 => 0x0E, _ => 0x0C }),
        _ => (),
    }
    let entries = || (0..4).map(|i| &first[446 + i * 16..][..16]);
    let is_table = first[510..] == [0x55, 0xAA] && entries().all(|e| matches!(e[0], 0 | 0x80)) && entries().any(|e| e[4] != 0 && long(e, 12) != 0);
    if is_table { None } else { Some(0) }
}

/// What people call the kind of a partition that has no file system that is known.
pub fn kind(kind: u8) -> &'static str {
    match kind {
        0 => "",
        0x01 => "FAT12",
        0x04 | 0x06 | 0x0E => "FAT16",
        0x07 => "exFAT or NTFS",
        0x0B | 0x0C => "FAT32",
        0x82 => "Linux swap",
        0x83 => "Linux",
        0xA8 | 0xAF => "Mac",
        CUT => "a change that was cut off",
        _ => "unknown",
    }
}
