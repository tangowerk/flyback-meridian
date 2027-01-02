//! Adds, removes, empties and names partitions. Each of these has one block that decides: before it is written all is as it was, with it all is new. So it doesn't
//! matter when the power goes. Only the four entries of an MBR are changed, or the list of an Amiga, and never with a doubt about the table.

use crate::{BLOCK, Medium, Part, Res, Shape, Table, amiga, dos, fat, put, read, tree::{Chains, END}, volume::volume, write};
use alloc::{format, string::String, vec, vec::Vec};
use flyback_storage::format::{self, Kind, Plan};

/// Goes on: blocks that are written, and how many there will be.
pub type Step<'a> = &'a mut dyn FnMut(u64, u64);

/// Zeros that are written at once.
const PIECE: u64 = crate::MOST as u64;
/// Bytes of a root folder that are looked through for a free place.
const LARGEST: usize = 4 << 20;

async fn zeros(m: &impl Medium, from: u64, count: u64, step: Step<'_>, all: u64) -> Res<()> {
    let mut at = 0;
    while at < count {
        let n = (count - at).min(PIECE);
        m.write(from + at, vec![0; n as usize * BLOCK]).await?;
        at += n;
        step(at, all);
    }
    Ok(())
}

/// File systems that can be made new.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Fat16,
    Fat32,
    Exfat,
    /// The Amiga's old one and its fast one.
    Ofs,
    Ffs,
}

impl Form {
    pub fn name(self) -> &'static str {
        match self {
            Form::Fat16 => "FAT16",
            Form::Fat32 => "FAT32",
            Form::Exfat => "exFAT",
            Form::Ofs => "OFS",
            Form::Ffs => "FFS",
        }
    }

    pub fn is_amiga(self) -> bool {
        matches!(self, Form::Ofs | Form::Ffs)
    }

    /// The name as this one can have it.
    pub fn label(self, name: &str) -> Res<String> {
        match self {
            Form::Ofs | Form::Ffs => amiga::label(name),
            Form::Exfat => Ok(format::label(Kind::Exfat, name)?),
            // The same for both.
            Form::Fat16 | Form::Fat32 => format::label(Kind::Fat32, name).map_err(|why| why.replace("FAT32", "FAT")),
        }
    }
}

/// What a partition is to have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct New {
    pub form: Form,
    /// See `Form::label`.
    pub label: String,
    /// Any number: the volume is known by it.
    pub serial: u32,
    /// Seconds since 1970, as the clock on the wall shows them: an Amiga's volume says when it was made.
    pub now: u64,
}

impl From<&Plan> for New {
    fn from(p: &Plan) -> Self {
        Self { form: if p.kind == Kind::Fat32 { Form::Fat32 } else { Form::Exfat }, label: p.label.clone(), serial: p.serial, now: 0 }
    }
}

impl From<&New> for New {
    fn from(n: &New) -> Self {
        n.clone()
    }
}

impl New {
    /// What the table calls it.
    fn kind(&self, table: &Table, from: u64, len: u64) -> u8 {
        match self.form {
            Form::Fat16 => dos::kind16(from, len),
            Form::Fat32 => if table.is_image && dos::is_near(from + len) { 0x0B } else { 0x0C },
            Form::Exfat => 0x07,
            Form::Ofs | Form::Ffs => 0,
        }
    }

    fn dos_kind(&self) -> u8 {
        (self.form == Form::Ffs) as u8
    }

    /// Blocks that have to be empty, and what is written then. Not for an Amiga.
    fn blocks(&self, table: &Table, from: u64, len: u64) -> Res<(u32, Vec<(u32, Vec<u8>)>)> {
        let (Ok(from), Ok(len)) = (u32::try_from(from), u32::try_from(len)) else { return Err("an MBR only knows the first 2 TB".into()) };
        let kind = match self.form {
            Form::Fat16 => return dos::fat16(from, len, &self.label, self.serial),
            Form::Exfat => Kind::Exfat,
            _ => Kind::Fat32,
        };
        let mut fresh = format::fresh(from, len, &Plan { kind, system: false, label: self.label.clone(), serial: self.serial })?;
        if kind == Kind::Fat32 && table.is_image {
            // Both copies of its first block say how the BIOS counts.
            fresh.blocks.iter_mut().filter(|b| b.0 == 0 || b.0 == 6).for_each(|b| put(&mut b.1, 24, &dos::COUNTS));
        }
        Ok((fresh.head, fresh.blocks))
    }

    /// Whether it can have this place.
    pub fn fits(&self, table: &Table, from: u64, len: u64) -> Res<()> {
        if self.form.is_amiga() { amiga::fits(len) } else { self.blocks(table, from, len).map(drop) }
    }
}

/// All of an image is one volume without a table, as an Amiga takes it.
pub async fn whole(m: &impl Medium, new: &New, step: Step<'_>) -> Res<()> {
    let len = amiga::whole(m.blocks());
    amiga::fits(len)?;
    zeros(m, 0, 16, &mut |_, _| (), 16).await?;
    amiga::fresh(m, 0, len, new.dos_kind(), &new.label, new.now, step).await
}

/// A new one with an empty file system. `place`: where nothing is. The table knows it last. Gives its number.
pub async fn add(m: &impl Medium, place: (u64, u64), new: impl Into<New>, step: Step<'_>) -> Res<u32> {
    let what = new.into();
    let table = Table::of(m).await?;
    table.may_change()?;
    let (from, len) = place;
    if len == 0 || !table.gaps().iter().any(|g| g.0 <= from && from.checked_add(len).is_some_and(|end| end <= g.0 + g.1)) {
        return Err("something is there already".into());
    }
    table.may_have(what.form)?;
    if let Some(rigid) = amiga::of(&table) {
        let part = Part { from, len, starts: table.parts.is_empty(), ..Part::default() };
        amiga::fresh(m, from, len, what.dos_kind(), &what.label, what.now, step).await?;
        rigid.add(m, &part, what.dos_kind()).await?;
        return Ok(table.parts.len() as u32 + 1);
    }
    let number = table.free().ok_or("its table has room for four partitions, and there are four")?;
    // In an image a PC starts from the first one.
    let starts = table.is_image && !table.parts.iter().any(|p| p.starts);
    let new = Part { number, from, len, kind: what.kind(&table, from, len), starts, ..Part::default() };
    let with = table.with(number, Some(&new))?;
    fill(m, &table, &new, &what, step).await?;
    m.write(0, with.to_vec()).await?;
    m.store().await?;
    Ok(number)
}

/// The file system itself, all of it stored.
async fn fill(m: &impl Medium, table: &Table, part: &Part, new: &New, step: Step<'_>) -> Res<()> {
    let (head, blocks) = new.blocks(table, part.from, part.len)?;
    let all = head as u64;
    zeros(m, part.from, all, step, all).await?;
    for (at, data) in blocks {
        let mut data = data;
        data.resize(data.len().next_multiple_of(BLOCK), 0);
        write(m, part.from + at as u64, &data).await?;
    }
    m.store().await
}

/// It is gone, with all that is on it.
pub async fn remove(m: &impl Medium, number: u32) -> Res<()> {
    let table = Table::of(m).await?;
    if table.find(number).is_none() {
        return Err(format!("it has no partition {number}"));
    }
    if let Some(rigid) = amiga::of(&table) {
        table.may_change()?;
        return rigid.remove(m, number).await;
    }
    m.write(0, table.with(number, None)?.to_vec()).await?;
    m.store().await
}

/// Empties one. First it goes out of the table, and comes back when it is done: if that is cut off its place is free.
pub async fn format(m: &impl Medium, number: u32, new: impl Into<New>, step: Step<'_>) -> Res<()> {
    let what = new.into();
    let table = Table::of(m).await?;
    table.may_change()?;
    let old = table.find(number).cloned().ok_or_else(|| format!("it has no partition {number}"))?;
    table.may_have(what.form)?;
    if let Some(rigid) = amiga::of(&table) {
        rigid.say(m, number, what.dos_kind()).await?;
        return amiga::fresh(m, old.from, old.len, what.dos_kind(), &what.label, what.now, step).await;
    }
    let new = Part { kind: what.kind(&table, old.from, old.len), ..old };
    let with = table.with(number, Some(&new))?;
    // Whether it is large enough has to be known before.
    what.fits(&table, new.from, new.len)?;
    m.write(0, table.with(number, None)?.to_vec()).await?;
    m.store().await?;
    fill(m, &table, &new, &what, step).await?;
    m.write(0, with.to_vec()).await?;
    m.store().await
}

/// Another name for a volume.
pub async fn name(m: &impl Medium, part: &Part, name: &str) -> Res<String> {
    let v = volume(m, part.from, part.len, false).await?;
    if v.kind.starts_with("Amiga") {
        return amiga::name(m, part, name).await;
    }
    let shape = v.shape.ok_or("it has no FAT and no exFAT: the name stays")?;
    let name = format::label(if matches!(shape, Shape::Fat(_)) { Kind::Fat32 } else { Kind::Exfat }, name)?;
    // The blocks of its root folder.
    let mut places = Vec::new();
    match &shape {
        Shape::Fat(f) if f.bits != 32 => places.extend((0..f.root_blocks as u64).map(|i| (f.reserved + f.copies * f.table_len) as u64 + i)),
        _ => {
            let chains = Chains::new(m, &shape, part.from);
            let mut at = match &shape {
                Shape::Fat(f) => f.root,
                Shape::Exfat(x) => x.root,
            };
            while at != END {
                if !shape.is_inside(at) || places.len() * BLOCK > LARGEST {
                    return Err("its root folder is damaged".into());
                }
                places.extend((0..shape.per_cluster() as u64).map(|i| shape.place(at) + i));
                at = chains.next(at).await?;
            }
        }
    }
    let mut root = Vec::new();
    for at in &places {
        root.extend(read(m, part.from + at, 1).await?);
    }
    let (entry, old) = match &shape {
        Shape::Fat(_) => {
            let mut e = [0; 32];
            e[..11].fill(b' ');
            put(&mut e, 0, name.as_bytes());
            e[11] = 0x08;
            (e, fat::label(&root))
        }
        Shape::Exfat(_) => {
            let letters: Vec<u8> = name.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
            let mut e = [0; 32];
            (e[0], e[1]) = (0x83, letters.len() as u8 / 2);
            put(&mut e, 2, &letters);
            (e, root.as_chunks::<32>().0.iter().take_while(|e| e[0] != 0).position(|e| matches!(e[0], 0x83 | 0x03)))
        }
    };
    let all = root.as_chunks::<32>().0;
    let is_gone = |e: &[u8; 32]| if matches!(shape, Shape::Fat(_)) { e[0] == 0xE5 } else { e[0] & 0x80 == 0 && e[0] != 0 };
    let i = match old {
        Some(i) => i,
        None => {
            let i = all.iter().position(|e| e[0] == 0 || is_gone(e)).ok_or("its root folder is full: there is no room for a name")?;
            // Behind the last entry there has to be an end again, whatever was written there long ago.
            if all[i][0] == 0 && all.get(i + 1).is_some_and(|e| e[0] != 0) {
                return Err("its root folder has no end where it should: the name stays".into());
            }
            i
        }
    };
    let (block, at) = (i * 32 / BLOCK, i * 32 % BLOCK);
    let mut b = root[block * BLOCK..][..BLOCK].to_vec();
    if old.is_some() && matches!(shape, Shape::Fat(_)) {
        // When it was written stays.
        put(&mut b, at, &entry[..12]);
    } else {
        put(&mut b, at, &entry);
    }
    m.write(part.from + places[block], b).await?;
    m.store().await?;
    // FAT has it a second time, where only old systems look.
    if let Shape::Fat(f) = &shape {
        let place = if f.bits == 32 { 71 } else { 43 };
        for at in [0].into_iter().chain((f.backup > 0).then_some(f.backup as u64)) {
            let mut b = read(m, part.from + at, 1).await?;
            if b[510..] == [0x55, 0xAA] && b[place - 5] == 0x29 {
                put(&mut b, place, &entry[..11]);
                m.write(part.from + at, b).await?;
            }
        }
        m.store().await?;
    }
    let now = volume(m, part.from, part.len, false).await?.label;
    if now != name { Err("the name isn't there now: that disk or its plug has a fault".into()) } else { Ok(name) }
}
