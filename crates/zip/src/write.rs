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

    /// The next file, whose bytes come with `add`, or a folder. `time`: seconds since 1970, as clocks show it here.
    pub fn begin(&mut self, name: &str, is_folder: bool, time: u64) -> Result<Vec<u8>, Fault> {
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
        head.extend(dos(time).to_le_bytes());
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

/// Time and date in two halves, as DOS had them: every two seconds from 1980 on.
fn dos(time: u64) -> u32 {
    let (days, rest) = (time / 86400, time % 86400);
    if !(3652..=50_402).contains(&days) {
        return 1 << 21 | 1 << 16;
    }
    // Years begin with March, so that the day more is at their end.
    let n = days + 719_468;
    let (era, n) = (n / 146_097, n % 146_097);
    let y = (n - n / 1460 + n / 36_524 - n / 146_096) / 365;
    let n = n - (365 * y + y / 4 - y / 100);
    let m = (5 * n + 2) / 153;
    let day = n - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = y + era * 400 + (month <= 2) as u64;
    let (hour, minute, second) = (rest / 3600, rest / 60 % 60, rest % 60);
    ((year - 1980) << 25 | month << 21 | day << 16 | hour << 11 | minute << 5 | (second / 2)) as u32
}
