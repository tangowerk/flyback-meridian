//! Tables of partitions: MBR with its chain of logical ones, GPT with both copies, or none at all.
//!
//! Only an MBR is changed here, and of it only the four places in block 0. That is one block, and a disk has it as it was or as it is to be, whenever the power
//! goes. So whatever a change has to write elsewhere is written and stored first.

use crate::{BLOCK, Block, Medium, Res, amiga::{self, Rigid}, block, change::Form, crc, dos, exfat, fat, long, put, quad, read, short, volume::other, words};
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
    /// That of an Amiga. Its partitions count in the order of their list.
    Rigid,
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
    pub(crate) rigid: Option<Rigid>,
    /// That of an old PC, see `Medium::is_image`.
    pub(crate) is_image: bool,
}

impl Table {
    pub async fn of(m: &impl Medium) -> Res<Self> {
        let blocks = m.blocks();
        let first = block(m, 0).await?;
        let whole = Part { from: 0, len: blocks, ..Part::default() };
        let mut table = Self { sort: Sort::Empty, parts: Vec::new(), doubt: None, blocks, extended: None, first, rigid: None, is_image: m.is_image() };
        // Its program may look like a table, so the file system is asked first.
        if matches!(fat::Fat::read(&first, blocks), Some(Ok(_))) || matches!(exfat::Exfat::read(&first, blocks), Some(Ok(_))) {
            (table.sort, table.parts) = (Sort::None, [whole].into());
            return Ok(table);
        }
        let is_table = first[510..] == [0x55, 0xAA] && (0..4).all(|i| matches!(first[446 + i * 16], 0 | 0x80));
        if !is_table {
            if amiga::is_volume(&first) {
                (table.sort, table.parts) = (Sort::None, [whole].into());
            } else if let Some(rigid) = amiga::table(m).await? {
                let is_broken = rigid.is_broken;
                (table.sort, table.parts, table.rigid) = (Sort::Rigid, amiga::parts(&rigid), Some(rigid));
                table.look();
                if is_broken {
                    table.doubt = Some("its list of partitions is damaged");
                }
            } else if is_foreign(m, &first).await {
                (table.sort, table.parts, table.doubt) = (Sort::None, [whole].into(), Some(FOREIGN));
            }
            return Ok(table);
        }
        if (0..4).any(|i| first[450 + i * 16] == 0xEE) {
            table.sort = Sort::Gpt;
            if !table.gpt(m).await? {
                table.doubt = Some("its table of partitions is damaged");
            }
            // Some have a few of them in the old table, too.
            let is_known = |(kind, from, len): (u8, u64, u64)| kind == 0xEE || len == 0 || table.parts.iter().any(|p| (p.from, p.len) == (from, len));
            if table.doubt.is_none() && !(0..4).all(|i| is_known(Self::entry(&first, i))) {
                table.doubt = Some("its two tables differ");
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
        table.look();
        if table.sort == Sort::Mbr && table.doubt.is_none() && table.counts_large(m).await? {
            table.doubt = Some("its table counts in blocks of 4096 bytes");
        }
        // Who has no partitions may have something else: a file system whose first block ends like a table.
        if (table.parts.is_empty() || table.doubt.is_some()) && is_foreign(m, &first).await {
            (table.sort, table.parts, table.doubt, table.extended) = (Sort::None, [whole].into(), Some(FOREIGN), None);
        } else if table.sort == Sort::Mbr && table.parts.is_empty() && table.doubt.is_none() && table.gpt(m).await? && !table.parts.is_empty() {
            (table.sort, table.doubt) = (Sort::Gpt, Some("its first block says nothing of its GPT"));
            table.parts.sort_by_key(|p| p.from);
        }
        // The image of a stick stays as sticks are.
        table.is_image &= table.sort == Sort::Mbr && (table.parts.is_empty() || table.parts.iter().any(|p| !p.from.is_multiple_of(ALIGN)));
        Ok(table)
    }

    /// Puts them in order, and sees whether that can be.
    fn look(&mut self) {
        self.parts.sort_by_key(|p| p.from);
        if self.parts.windows(2).any(|p| p[1].from < p[0].end()) || self.parts.iter().any(|p| p.from == 0 || p.len == 0) {
            self.doubt = Some("its partitions overlap");
        } else if self.parts.iter().any(|p| p.from.checked_add(p.len).is_none_or(|end| end > self.blocks)) {
            self.doubt = Some("a partition is larger than the disk");
        }
    }

    /// A new one for an image, without partitions: an Amiga's or a PC's. It isn't there before `store`.
    pub fn blank(m: &impl Medium, amiga: bool, serial: u32) -> Res<Self> {
        let blocks = m.blocks();
        let rigid = if amiga { Some(amiga::blank(blocks)?) } else { None };
        let first = if amiga { [0; crate::BLOCK] } else { dos::blank(serial) };
        Ok(Self { sort: if amiga { Sort::Rigid } else { Sort::Mbr }, parts: Vec::new(), doubt: None, blocks, extended: None, first, rigid, is_image: m.is_image() })
    }

    /// A blank one takes the place of whatever was there.
    pub async fn store(&self, m: &impl Medium) -> Res<()> {
        if let Some(rigid) = &self.rigid {
            return rigid.store(m).await;
        }
        crate::wipe(m).await?;
        m.write(0, self.first.to_vec()).await?;
        m.store().await
    }

    /// Partitions begin and end at such places, and not before the second.
    fn steps(&self) -> (u64, u64) {
        match &self.rigid {
            Some(rigid) => (rigid.cylinder.max(1), rigid.room.0),
            _ if self.is_image => (dos::CYLINDER, dos::TRACK),
            _ => (ALIGN, ALIGN),
        }
    }

    /// Up to where they may go.
    fn end(&self) -> u64 {
        match &self.rigid {
            Some(rigid) => rigid.room.1,
            _ if self.is_image => self.blocks.min(u32::MAX as u64) / dos::CYLINDER * dos::CYLINDER,
            _ => self.blocks.saturating_sub(END).min(if self.sort == Sort::Mbr { u32::MAX as u64 } else { u64::MAX }),
        }
    }

    /// The length of a partition from here on that is as large as this, or a little smaller, and ends where one may end.
    pub fn round(&self, from: u64, len: u64) -> u64 {
        let step = self.steps().0;
        // On a disk it is the length that counts: others may have begun it anywhere.
        if step == ALIGN { len / ALIGN * ALIGN } else { (from.saturating_add(len) / step * step).saturating_sub(from) }
    }

    /// The smallest step for a length.
    pub fn step(&self) -> u64 {
        self.steps().0
    }

    fn entry(b: &Block, i: usize) -> (u8, u64, u64) {
        let at = 446 + i * 16;
        (b[at + 4], long(b, at + 8) as u64, long(b, at + 12) as u64)
    }

    async fn mbr(&mut self, m: &impl Medium) -> Res<()> {
        let mut next = 5;
        for i in 0..4 {
            let (kind, from, len) = Self::entry(&self.first, i);
            // Some have a length and no kind: what is there belongs to somebody all the same.
            if len == 0 {
                if kind != 0 {
                    self.doubt = Some("an entry of its table makes no sense");
                }
                continue;
            }
            if !matches!(kind, 0x05 | 0x0F | 0x85) {
                self.parts.push(Part { number: i as u32 + 1, from, len, kind, starts: self.first[446 + i * 16] == 0x80, ..Part::default() });
                continue;
            }
            self.extended = Some((from, len));
            let mut at = from;
            for n in 0..=PARTITIONS {
                let b = if at == 0 || at >= self.blocks { None } else { block(m, at).await.ok() };
                let Some(b) = b.filter(|b| b[510..] == [0x55, 0xAA] && n < PARTITIONS) else {
                    self.doubt = Some("its chain of partitions is damaged");
                    break;
                };
                let ((kind, inside, len), (more, to, _)) = (Self::entry(&b, 0), Self::entry(&b, 1));
                if len > 0 {
                    self.parts.push(Part { number: next, from: at + inside, len, kind, ..Part::default() });
                }
                next += 1;
                if !matches!(more, 0x05 | 0x0F | 0x85) || to == 0 {
                    if more != 0 || (2..4).any(|i| Self::entry(&b, i) != (0, 0, 0)) {
                        self.doubt = Some("its chain of partitions is damaged");
                    }
                    break;
                }
                at = from + to;
            }
        }
        Ok(())
    }

    /// Disks in some old cases have blocks of 4096 bytes, and another case shows the same disk with 512: then all is eight times as far inside.
    async fn counts_large(&self, m: &impl Medium) -> Res<bool> {
        for p in &self.parts {
            let Some(there) = p.from.checked_mul(8).filter(|at| *at < self.blocks && !self.parts.iter().any(|p| p.from == *at)) else { continue };
            let (here, there) = (block(m, p.from).await, block(m, there).await);
            let is_one = |b: &Res<Block>| b.as_ref().is_ok_and(|b| begins_something(b, self.blocks));
            if !is_one(&here) && is_one(&there) {
                return Ok(true);
            }
        }
        Ok(false)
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
                let len = last.checked_sub(from).and_then(|n| n.checked_add(1));
                let (Some(len), true) = (len, self.parts.len() < PARTITIONS) else {
                    self.doubt = Some("its table has entries that make no sense");
                    continue;
                };
                self.parts.push(Part { number, from, len, kind: 0, name, starts: quad(e, 48) & 4 != 0 });
            }
            // Where its copies lie has to be known, or they would be taken for empty places.
            let is_usual = if at == 1 { first < ALIGN && quad(&head, 32) == self.blocks - 1 } else { first >= self.blocks.saturating_sub(ALIGN / 8) };
            self.doubt = self.doubt.or(doubt).or((!is_usual).then_some("its second table isn't at its end"));
            return Ok(true);
        }
        Ok(false)
    }

    pub fn find(&self, number: u32) -> Option<&Part> {
        self.parts.iter().find(|p| p.number == number)
    }

    /// Nothing that is known here, but its first block has something in it: that may be all that somebody has.
    pub fn is_riddle(&self) -> bool {
        self.sort == Sort::Empty && self.first.iter().any(|b| *b != 0)
    }

    /// Where nothing is, aligned, and worth it: from and length.
    pub fn gaps(&self) -> Vec<(u64, u64)> {
        if !matches!(self.sort, Sort::Mbr | Sort::Gpt | Sort::Rigid) {
            return Vec::new();
        }
        let mut taken: Vec<(u64, u64)> = self.parts.iter().map(|p| (p.from, p.end())).chain(self.extended.map(|(from, len)| (from, from + len))).collect();
        let ((step, first), end) = (self.steps(), self.end());
        taken.push((end, end));
        taken.sort();
        let (mut at, mut all) = (first, Vec::new());
        for (from, to) in taken {
            let len = (from.min(end) / step * step).saturating_sub(at);
            if len >= step / 2 {
                all.push((at, len));
            }
            at = at.max(to.checked_next_multiple_of(step).unwrap_or(u64::MAX));
        }
        all
    }

    /// How far this one could go on behind its end.
    pub fn reach(&self, part: &Part) -> u64 {
        let step = self.steps().0;
        let end = self.end().min(u32::MAX as u64) / step * step;
        let next = self.parts.iter().map(|p| p.from).chain(self.extended.map(|e| e.0)).filter(|from| *from >= part.end()).min();
        next.unwrap_or(end).max(part.end()) - part.from
    }

    /// Why nothing of it can be changed, if so.
    pub fn may_change(&self) -> Res<()> {
        match (self.sort, self.doubt) {
            (_, Some(why)) => Err(format!("{why}: it stays as it is")),
            (Sort::Mbr | Sort::Rigid, _) => Ok(()),
            (Sort::Gpt, _) => Err("its table is a GPT, which can only be read here. format makes the whole disk new, with an MBR".into()),
            (Sort::None, _) => Err("it has no table: one file system has all of the disk".into()),
            (Sort::Empty, _) => Err("there is no table on it: format makes the whole disk new".into()),
        }
    }

    /// Why it can't have such a file system, if so.
    pub fn may_have(&self, form: Form) -> Res<()> {
        match (self.sort == Sort::Rigid, form.is_amiga()) {
            (true, false) => Err("its table is an Amiga's, with OFS or FFS".into()),
            (false, true) => Err("its table is a PC's, with FAT16, FAT32 or exFAT".into()),
            _ => Ok(()),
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
        if self.sort != Sort::Mbr {
            return Err("only an MBR can be changed like this".into());
        }
        let i = number.checked_sub(1).filter(|i| *i < 4).ok_or("one of the logical partitions: these can only be read here")? as usize;
        let at = 446 + i * 16;
        let mut b = self.first;
        let was = b[at];
        b[at..at + 16].fill(0);
        if let Some(p) = new {
            let (from, len) = (u32::try_from(p.from).ok(), u32::try_from(p.len).ok());
            let (Some(from), Some(len)) = (from, len) else { return Err("an MBR only knows the first 2 TB".into()) };
            // Places in cylinders and heads, which only an old DOS has a use for, say that they can't tell, but in an image.
            let place = |block: u64| if self.is_image { dos::place(block) } else { dos::FAR };
            put(&mut b, at, &[if p.starts { was | 0x80 } else { 0 }]);
            put(&mut b, at + 1, &place(p.from));
            put(&mut b, at + 4, &[p.kind]);
            put(&mut b, at + 5, &place(p.end() - 1));
            put(&mut b, at + 8, &from.to_le_bytes());
            put(&mut b, at + 12, &len.to_le_bytes());
        }
        Ok(b)
    }

    /// The first number in the table that is free.
    pub fn free(&self) -> Option<u32> {
        (0..4).find(|i| matches!(Self::entry(&self.first, *i), (0, _, 0))).map(|i| i as u32 + 1)
    }
}

const FOREIGN: &str = "its file system can only be copied here, block by block";

/// The first block of a file system, whether it can be used here or not.
fn begins_something(b: &Block, blocks: u64) -> bool {
    let jumps = b[0] == 0xE9 || (b[0], b[2]) == (0xEB, 0x90);
    fat::Fat::read(b, blocks).is_some() || exfat::Exfat::read(b, blocks).is_some() || b[3..11] == *b"NTFS    " || jumps && matches!(short(b, 11), 512 | 1024 | 2048 | 4096)
}

/// Whether all of the disk is one file system of a kind that isn't understood.
async fn is_foreign(m: &impl Medium, first: &Block) -> bool {
    begins_something(first, m.blocks()) || !other(m, 0, m.blocks(), first).await.is_empty()
}

/// So many blocks an image has to have that begins like this, by what it says of itself. 0: it says nothing.
pub fn least(head: &[u8]) -> u64 {
    let Some((first, rest)) = head.split_first_chunk::<BLOCK>() else { return 0 };
    if let Some(Ok(f)) = fat::Fat::read(first, u64::MAX) {
        return f.blocks;
    }
    if let Some(Ok(x)) = exfat::Exfat::read(first, u64::MAX) {
        return x.blocks;
    }
    if first[3..11] == *b"NTFS    " {
        return quad(first, 40).saturating_add(1).saturating_mul(short(first, 11) as u64 / 512);
    }
    if first[510..] == [0x55, 0xAA] && (0..4).all(|i| matches!(first[446 + i * 16], 0 | 0x80)) {
        let parts = (0..4).map(|i| Table::entry(first, i)).filter(|e| e.0 != 0xEE).map(|e| if e.2 == 0 { 0 } else { e.1 + e.2 }).max().unwrap_or(0);
        // A GPT knows where its second copy is.
        return if rest.starts_with(b"EFI PART") { parts.max(quad(rest, 32).saturating_add(1)) } else { parts };
    }
    let rigid = head.as_chunks::<BLOCK>().0.iter().take(16).find(|b| b[..4] == *b"RDSK");
    rigid.map_or(0, |b| (64..76).step_by(4).map(|at| crate::big(b, at) as u64).fold(1, u64::saturating_mul))
}

/// What an image that begins like this is, for an entry of a table: the kind of its file system, 0 for one that isn't known. `None`: it is a whole disk, with a table of
/// its own.
pub fn looks(first: &Block, blocks: u64) -> Option<u8> {
    match (exfat::Exfat::read(first, blocks), fat::Fat::read(first, blocks)) {
        (Some(Ok(_)), _) => return Some(7),
        (_, Some(Ok(f))) => return Some(match f.bits { 12 => 1, 16 => 0x0E, _ => 0x0C }),
        _ if first[3..11] == *b"NTFS    " => return Some(7),
        _ if first[..4] == *b"RDSK" || first[..2] == *b"ER" => return None,
        _ => (),
    }
    let entries = || (0..4).map(|i| &first[446 + i * 16..][..16]);
    let is_table = first[510..] == [0x55, 0xAA] && entries().all(|e| matches!(e[0], 0 | 0x80)) && entries().any(|e| long(e, 12) != 0);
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
