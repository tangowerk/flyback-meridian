//! A machine as a folder: its memory, what is in its chips, and its disk if it has one. For looking and changing between two
//! pictures.
//!
//! ```text
//! cpu/{a,pc,...}   video/{border,...}   sound/{volume,...}   disk/*   memory
//! ```
//!
//! A machine says what it has with `Values`, and the paths are the same for all.

use alloc::{format, string::{String, ToString}, vec::Vec};
use core::task::Poll;

use luneo_beam_home::{Answer, Entry, Fault, Kind};

/// A machine as a folder. Paths are those in it: "", "disk", "video/border". `Pending`: ask the same again, soon.
pub trait Inside {
    /// Folders first, then by name.
    fn list(&mut self, path: &str) -> Answer<Vec<Entry>>;

    fn entry(&mut self, path: &str) -> Answer<Entry>;

    /// How many bytes there were at `from`; 0: the end.
    fn read(&mut self, path: &str, from: u64, buffer: &mut [u8]) -> Answer<usize>;

    /// Memory is written where `from` says, as the processor would. A file on the disk begins anew with 0, otherwise it ends behind `data`.
    fn write(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<()>;

    fn remove(&mut self, path: &str) -> Answer<()>;

    /// Only of files on the disk.
    fn rename(&mut self, from: &str, to: &str) -> Answer<()>;

    /// Free and all bytes on the disk.
    fn room(&mut self, path: &str) -> Answer<(u64, u64)>;
}

/// What a machine has to show. That makes it `Inside`.
pub(crate) trait Values: 'static {
    /// Where the values are.
    type Chips;
    /// Folders with values. Both in the order of their names, like all folders.
    const FOLDERS: &'static [(&'static str, &'static [Value<Self::Chips>])];
    /// Bytes that the processor sees.
    const MEMORY: usize = 0;

    /// The same of one that has more or less of it.
    fn memory(&self) -> usize {
        Self::MEMORY
    }

    fn chips(&self) -> &Self::Chips;

    fn chips_mut(&mut self) -> &mut Self::Chips;

    /// The memory from an address on. Looking changes nothing. Never asked for more than there is.
    fn look(&mut self, from: usize, out: &mut [u8]);

    fn poke(&mut self, address: usize, value: u8);

    /// `None`: this one has no disk.
    fn disk(&mut self) -> Option<&mut dyn Files> {
        None
    }
}

/// The files on a machine's disk, by their names on the PC.
pub(crate) trait Files {
    fn list(&mut self) -> Answer<Vec<Entry>>;
    fn entry(&mut self, name: &str) -> Answer<Entry>;
    fn contents(&mut self, name: &str) -> Answer<Vec<u8>>;
    fn write(&mut self, name: &str, from: u64, data: &[u8]) -> Answer<()>;
    fn remove(&mut self, name: &str) -> Answer<()>;
    fn rename(&mut self, from: &str, to: &str) -> Answer<()>;
    fn room(&mut self) -> Answer<(u64, u64)>;
}

/// A number in a chip, or words to be read.
pub(crate) struct Value<C: 'static> {
    name: &'static str,
    most: u16,
    /// An address, as people write it.
    hex: bool,
    get: Get<C>,
    /// `None`: only to look at.
    set: Option<fn(&mut C, u16)>,
}

enum Get<C: 'static> {
    Number(fn(&C) -> u32),
    Words(fn(&C) -> String),
}

impl<C> Value<C> {
    pub const fn new(name: &'static str, most: u16, get: fn(&C) -> u32, set: fn(&mut C, u16)) -> Self {
        Self { name, most, hex: false, get: Get::Number(get), set: Some(set) }
    }

    /// Only to look at.
    pub const fn fixed(name: &'static str, get: fn(&C) -> u32) -> Self {
        Self { name, most: u16::MAX, hex: false, get: Get::Number(get), set: None }
    }

    /// Only to look at.
    pub const fn words(name: &'static str, get: fn(&C) -> String) -> Self {
        Self { name, most: 0, hex: false, get: Get::Words(get), set: None }
    }

    pub const fn hex(self) -> Self {
        Self { hex: true, ..self }
    }

    fn text(&self, chips: &C) -> String {
        match self.get {
            Get::Number(get) if self.hex => format!("${:04x}", get(chips)),
            Get::Number(get) => get(chips).to_string(),
            Get::Words(get) => get(chips),
        }
    }

    fn entry(&self, chips: &C) -> Entry {
        entry(self.name, Kind::Value, self.text(chips).len())
    }

    fn write(&self, chips: &mut C, text: &[u8]) -> Result<(), Fault> {
        let set = self.set.ok_or(Fault::ReadOnly)?;
        let text = core::str::from_utf8(text).unwrap_or("").trim();
        let number = match text.strip_prefix('$').or(text.strip_prefix("0x")) {
            Some(digits) => u16::from_str_radix(digits, 16),
            None => text.parse(),
        };
        let number = number.ok().filter(|n| *n <= self.most).ok_or_else(|| Fault::Other(format!("{} takes a number from 0 to {}", self.name, self.most)))?;
        set(chips, number);
        Ok(())
    }
}

pub(crate) fn entry(name: &str, kind: Kind, size: usize) -> Entry {
    Entry { name: name.to_string(), kind, size: size as u64, time: 0 }
}

const DISK: &str = "disk";

enum Place<'a, C: 'static> {
    Root,
    Disk,
    OnDisk(&'a str),
    Memory,
    Values(&'static [Value<C>]),
    Value(&'static Value<C>),
}

fn place<'a, M: Values>(m: &mut M, path: &'a str) -> Result<Place<'a, M::Chips>, Fault> {
    let path = path.trim_matches('/');
    let (first, rest) = path.split_once('/').unwrap_or((path, ""));
    let is = |name: &str| first.eq_ignore_ascii_case(name);
    if path.is_empty() {
        return Ok(Place::Root);
    }
    if is(DISK) && m.disk().is_some() {
        return Ok(if rest.is_empty() { Place::Disk } else { Place::OnDisk(rest) });
    }
    if is("memory") {
        return if rest.is_empty() { Ok(Place::Memory) } else { Err(Fault::NotAFolder) };
    }
    let values = M::FOLDERS.iter().find(|(name, _)| is(name)).ok_or(Fault::NotFound)?.1;
    if rest.is_empty() {
        return Ok(Place::Values(values));
    }
    values.iter().find(|v| v.name.eq_ignore_ascii_case(rest)).map(Place::Value).ok_or(Fault::NotFound)
}

/// The disk, where `place` has seen one.
fn disk<M: Values>(m: &mut M) -> Result<&mut dyn Files, Fault> {
    m.disk().ok_or(Fault::NotFound)
}

impl<M: Values> Inside for M {
    fn list(&mut self, path: &str) -> Answer<Vec<Entry>> {
        Poll::Ready(match place(self, path)? {
            Place::Root => {
                let mut folders: Vec<&str> = M::FOLDERS.iter().map(|f| f.0).chain(self.disk().map(|_| DISK)).collect();
                folders.sort_unstable();
                Ok(folders.into_iter().map(|f| entry(f, Kind::Folder, 0)).chain([entry("memory", Kind::File, self.memory())]).collect())
            }
            Place::Values(values) => Ok(values.iter().map(|v| v.entry(self.chips())).collect()),
            Place::Disk => return disk(self)?.list(),
            Place::OnDisk(name) if name.contains('/') => Err(Fault::NotFound),
            _ => Err(Fault::NotAFolder),
        })
    }

    fn entry(&mut self, path: &str) -> Answer<Entry> {
        Poll::Ready(match place(self, path)? {
            Place::Root | Place::Disk | Place::Values(_) => Ok(entry(path.trim_matches('/').rsplit('/').next().unwrap_or(""), Kind::Folder, 0)),
            Place::Memory => Ok(entry("memory", Kind::File, self.memory())),
            Place::Value(value) => Ok(value.entry(self.chips())),
            Place::OnDisk(name) => return disk(self)?.entry(name),
        })
    }

    fn read(&mut self, path: &str, from: u64, buffer: &mut [u8]) -> Answer<usize> {
        let mut give = |data: &[u8]| {
            let data = data.get(from as usize..).unwrap_or_default();
            let n = data.len().min(buffer.len());
            buffer[..n].copy_from_slice(&data[..n]);
            n
        };
        Poll::Ready(match place(self, path)? {
            Place::Root | Place::Disk | Place::Values(_) => Err(Fault::IsAFolder),
            Place::Value(value) => Ok(give(value.text(self.chips()).as_bytes())),
            Place::Memory => {
                let from = from.min(self.memory() as u64) as usize;
                let n = buffer.len().min(self.memory() - from);
                self.look(from, &mut buffer[..n]);
                Ok(n)
            }
            Place::OnDisk(name) => match disk(self)?.contents(name) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(data) => data.map(|d| give(&d)),
            },
        })
    }

    fn write(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<()> {
        Poll::Ready(match place(self, path)? {
            Place::Root | Place::Disk | Place::Values(_) => Err(Fault::IsAFolder),
            Place::Value(value) if from == 0 => value.write(self.chips_mut(), data),
            Place::Value(_) => Err(Fault::Other("a value is written in one piece".to_string())),
            Place::Memory if from.saturating_add(data.len() as u64) > self.memory() as u64 => Err(Fault::Full),
            Place::Memory => {
                (from as usize..).zip(data).for_each(|(address, b)| self.poke(address, *b));
                Ok(())
            }
            Place::OnDisk(name) => return disk(self)?.write(name, from, data),
        })
    }

    fn remove(&mut self, path: &str) -> Answer<()> {
        match place(self, path)? {
            Place::OnDisk(name) => disk(self)?.remove(name),
            _ => Poll::Ready(Err(Fault::ReadOnly)),
        }
    }

    fn rename(&mut self, from: &str, to: &str) -> Answer<()> {
        match (place(self, from)?, place(self, to)) {
            (Place::OnDisk(from), Ok(Place::OnDisk(to))) => disk(self)?.rename(from, to),
            _ => Poll::Ready(Err(Fault::ReadOnly)),
        }
    }

    fn room(&mut self, path: &str) -> Answer<(u64, u64)> {
        match place(self, path)? {
            Place::Disk | Place::OnDisk(_) => disk(self)?.room(),
            _ => Poll::Ready(Ok((0, self.memory() as u64))),
        }
    }
}
