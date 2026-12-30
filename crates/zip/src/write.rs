//! Makes a .zip from front to back: what goes on a stick or through a pipe can't be changed afterwards, so sizes stand behind each file and in the list.

use crate::{Fault, LONGEST, MOST, crc, deflate::Deflate};
use alloc::vec::Vec;

/// Sizes stand behind it.
const LATE: u16 = 1 << 3;
const UTF8: u16 = 1 << 11;

struct File {
    deflate: Deflate,
    sum: u32,
    size: u64,
    /// Where its packed bytes begin.
    from: u64,
}

/// All that it gives has to be written one behind the other.
#[derive(Default)]
pub struct Zip {
    list: Vec<u8>,
    /// Where the last one begins in it.
    last: usize,
    count: usize,
    at: u64,
    file: Option<File>,
}

impl Zip {
    pub fn new() -> Self {
        Self::default()
    }

    /// The next file, whose bytes come with `add`, or a folder. `date` and `clock` as DOS had them.
    pub fn begin(&mut self, name: &str, is_folder: bool, [date, clock]: [u16; 2]) -> Result<Vec<u8>, Fault> {
        if self.count == MOST {
            return Err(Fault::TooMany);
        }
        let len = name.len() + is_folder as usize;
        if len > LONGEST {
            return Err(Fault::Name);
        }
        let (flags, method) = if is_folder { (0, 0) } else { (LATE, 8) };
        let flags = flags | if name.is_ascii() { 0 } else { UTF8 };
        let mut head = Vec::new();
        [20, flags, method].iter().for_each(|n: &u16| head.extend(n.to_le_bytes()));
        // Unknown: the first day there is.
        head.extend([clock, if date == 0 { 1 << 5 | 1 } else { date }].map(u16::to_le_bytes).as_flattened());
        head.extend([0; 12]);
        head.extend((len as u16).to_le_bytes());
        let named = |out: &mut Vec<u8>| {
            out.extend(name.as_bytes());
            out.extend(if is_folder { &b"/"[..] } else { b"" });
        };
        self.last = self.list.len();
        self.list.extend(b"PK\x01\x02\x14\0");
        self.list.extend(&head);
        // No more of it, no remark, the first part of one, nothing about it; the second bit tells old systems that it is a folder.
        self.list.extend([0, 0, 0, 0, 0, 0, 0, 0, if is_folder { 0x10 } else { 0 }, 0, 0, 0]);
        self.list.extend(u32::try_from(self.at).map_err(|_| Fault::Zip64)?.to_le_bytes());
        named(&mut self.list);
        let mut out = Vec::from(*b"PK\x03\x04");
        out.extend(&head);
        out.extend([0, 0]);
        named(&mut out);
        self.count += 1;
        self.at += out.len() as u64;
        if !is_folder {
            self.file = Some(File { deflate: Deflate::new(), sum: !0, size: 0, from: self.at });
        }
        Ok(out)
    }

    /// Takes the next bytes of the file, and gives what is packed by now: often nothing.
    pub fn add(&mut self, data: &[u8]) -> Vec<u8> {
        let Some(f) = &mut self.file else { return Vec::new() };
        (f.sum, f.size) = (crc(f.sum, data), f.size + data.len() as u64);
        let out = f.deflate.add(data);
        self.at += out.len() as u64;
        out
    }

    /// The rest of the file.
    pub fn end(&mut self) -> Result<Vec<u8>, Fault> {
        let Some(f) = self.file.take() else { return Ok(Vec::new()) };
        let mut out = f.deflate.finish();
        let long = |n: u64| u32::try_from(n).ok().filter(|n| *n < u32::MAX).ok_or(Fault::Zip64);
        let (packed, size) = (long(self.at + out.len() as u64 - f.from)?, long(f.size)?);
        let sizes = [!f.sum, packed, size].map(u32::to_le_bytes);
        let at = self.last + 16;
        self.list[at..at + 12].copy_from_slice(sizes.as_flattened());
        out.extend(b"PK\x07\x08");
        out.extend(sizes.as_flattened());
        self.at += out.len() as u64;
        Ok(out)
    }

    /// The list, which ends it.
    pub fn finish(self) -> Result<Vec<u8>, Fault> {
        let (mut out, at) = (self.list, u32::try_from(self.at).ok().filter(|n| *n < u32::MAX).ok_or(Fault::Zip64)?);
        let (list, count) = (out.len() as u32, (self.count as u16).to_le_bytes());
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend([count, count].as_flattened());
        out.extend([list, at].map(u32::to_le_bytes).as_flattened());
        out.extend([0, 0]);
        Ok(out)
    }
}
