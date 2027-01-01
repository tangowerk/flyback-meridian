//! A program in a file: an ELF file for 64 bit ARM without shared libraries, at whatever address (`-static-pie`, as most compilers make it), or linked to
//! the place where Flyback has it.

use crate::{
    Host, Registers,
    noise::Noise,
    space::{BASE, PROGRAM, PROGRAM_END, Rights, STACK_TOP, Space, UNIT, Wrong},
};
use alloc::{string::String, vec, vec::Vec};
use core::{fmt, ops::Range};

/// No file is larger: whoever reads one needs to know before.
pub const MOST_FILE: usize = 16 << 20;
const PARTS: usize = 32;
/// Of its words and values together.
const MOST_WORDS: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    NoProgram,
    /// For another kind of processor.
    Other,
    Shared,
    /// It wants to be at an address that it can't have.
    Fixed,
    Damaged,
    /// Code that it could write to.
    Both,
    TooLarge,
    Words,
    Full,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Error::NoProgram => "not a program",
            Error::Other => "a program for another processor: this one is a 64 bit ARM",
            Error::Shared => "it needs shared libraries, which there are none of here: link it with -static-pie",
            Error::Fixed => "it wants to be at a fixed address: link it with -static-pie (zig: -static -pie)",
            Error::Damaged => "the file is damaged",
            Error::Both => "it has code that it could write to: link it with -z max-page-size=65536",
            Error::TooLarge => "the program is too large",
            Error::Words => "too many words for a program",
            Error::Full => "there is no more memory for it",
        })
    }
}

impl core::error::Error for Error {}

impl From<Wrong> for Error {
    fn from(why: Wrong) -> Self {
        if why == Wrong::Full { Error::Full } else { Error::TooLarge }
    }
}

/// Whether a file that begins like this may be one: then nobody takes it for a text.
pub fn is_program(start: &[u8]) -> bool {
    start.starts_with(b"\x7fELF")
}

fn number<const N: usize>(file: &[u8], at: usize) -> Result<u64, Error> {
    let bytes = at.checked_add(N).and_then(|end| file.get(at..end)).ok_or(Error::Damaged)?;
    Ok(bytes.iter().rev().fold(0, |n, b| n << 8 | *b as u64))
}

pub struct Program {
    entry: u64,
    /// Where it sees its own table of parts, 0: nowhere; and how many there are.
    parts: u64,
    count: u64,
}

struct Part {
    from: usize,
    bytes: usize,
    /// From `BASE` on.
    at: usize,
    all: usize,
    rights: Rights,
}

impl Part {
    fn units(&self) -> Range<usize> {
        self.at / UNIT..(self.at + self.all).div_ceil(UNIT)
    }
}

struct Plan {
    parts: Vec<Part>,
    entry: u64,
    shift: u64,
    sees_table: u64,
    count: usize,
}

/// Whether a file is a program that can run here, before anybody has the memory for it.
pub fn check(file: &[u8]) -> Result<(), Error> {
    plan(file).map(drop)
}

fn plan(file: &[u8]) -> Result<Plan, Error> {
    const AARCH64: u64 = 183;
    const FIXED: u64 = 2;
    const ANYWHERE: u64 = 3;
    const LOADED: u64 = 1;
    const LINKER: u64 = 3;
    const PART: usize = 56;
    if !is_program(file) {
        return Err(Error::NoProgram);
    }
    if file.len() > MOST_FILE {
        return Err(Error::TooLarge);
    }
    // 64 bit, little endian.
    if file.get(4..6) != Some(&[2, 1]) || number::<2>(file, 18)? != AARCH64 {
        return Err(Error::Other);
    }
    let shift = match number::<2>(file, 16)? {
        ANYWHERE => (BASE + PROGRAM * UNIT) as u64,
        FIXED => 0,
        _ => return Err(Error::NoProgram),
    };
    let table = usize::try_from(number::<8>(file, 32)?).map_err(|_| Error::Damaged)?;
    let count = number::<2>(file, 56)? as usize;
    if number::<2>(file, 54)? as usize != PART || !(1..=PARTS).contains(&count) {
        return Err(Error::Damaged);
    }
    let (mut parts, mut sees_table) = (Vec::new(), 0);
    for i in 0..count {
        let head = table.checked_add(i * PART).ok_or(Error::Damaged)?;
        match number::<4>(file, head)? {
            LINKER => return Err(Error::Shared),
            LOADED => (),
            _ => continue,
        }
        let flags = number::<4>(file, head + 4)?;
        let [from, address, bytes, all] = [8, 16, 32, 40].map(|n| number::<8>(file, head + n));
        let (from, address, bytes, all) = (from?, address?, bytes?, all?);
        if all == 0 {
            continue;
        }
        let at = address.checked_add(shift).and_then(|a| a.checked_sub(BASE as u64)).ok_or(Error::Fixed)?;
        if at < UNIT as u64 {
            return Err(Error::Fixed);
        }
        if at.checked_add(all).is_none_or(|end| end > (PROGRAM_END * UNIT) as u64) {
            return Err(if shift == 0 { Error::Fixed } else { Error::TooLarge });
        }
        if bytes > all || from.checked_add(bytes).is_none_or(|end| end > file.len() as u64) {
            return Err(Error::Damaged);
        }
        if (from..from + bytes).contains(&(table as u64)) {
            sees_table = address + shift + (table as u64 - from);
        }
        // No linker makes two of the same place, and 32 parts of 16 MB each, one over the other, would take long to copy.
        if parts.iter().any(|p: &Part| (at as usize) < p.at + p.all && p.at < (at + all) as usize) {
            return Err(Error::Damaged);
        }
        let rights = Rights { read: flags & 4 != 0, write: flags & 2 != 0, run: flags & 1 != 0 };
        parts.push(Part { from: from as usize, bytes: bytes as usize, at: at as usize, all: all as usize, rights });
    }
    // Rights are for whole units: whoever shares one has those of both.
    let shares = |a: &Part, b: &Part| a.units().start < b.units().end && b.units().start < a.units().end;
    if parts.iter().any(|a| a.rights.write && parts.iter().any(|b| b.rights.run && shares(a, b))) {
        return Err(Error::Both);
    }
    let entry = number::<8>(file, 24)?.wrapping_add(shift);
    if !entry.is_multiple_of(4) || !parts.iter().any(|p| p.rights.run && (p.at..p.at + p.bytes).contains(&(entry as usize).wrapping_sub(BASE))) {
        return Err(Error::Damaged);
    }
    Ok(Plan { parts, entry, shift, sees_table, count })
}

pub fn load(host: &mut dyn Host, space: &mut Space, file: &[u8]) -> Result<Program, Error> {
    let Plan { parts, entry, shift, sees_table, count } = plan(file)?;
    let mut end = 0;
    for p in &parts {
        end = end.max(p.units().end);
        space.reserve(p.units(), p.rights);
    }
    for p in &parts {
        space.fill(host, p.at, &file[p.from..p.from + p.bytes])?;
    }
    space.show(host)?;
    space.begin_heap(end);
    space.shift = shift;
    Ok(Program { entry, parts: sees_table, count: count as u64 })
}

/// What lies on its stack when it begins, as Linux has it: words, values, and numbers about the system.
pub fn stack(host: &mut dyn Host, space: &mut Space, program: &Program, words: &[String], values: &[String], noise: &mut Noise) -> Result<Registers, Error> {
    let len: usize = words.iter().chain(values).map(|w| w.len() + 9).sum();
    if len > MOST_WORDS || words.iter().chain(values).any(|w| w.contains('\0')) {
        return Err(Error::Words);
    }
    let mut random = [0; 16];
    noise.fill(&mut random);
    let (mut texts, mut places) = (random.to_vec(), Vec::new());
    for word in words.iter().chain(values) {
        places.push(texts.len());
        texts.extend_from_slice(word.as_bytes());
        texts.push(0);
    }
    let texts_at = (STACK_TOP - 16 - texts.len() as u64) & !15;
    let at = |i: usize| texts_at + places[i] as u64;
    let mut all = vec![words.len() as u64];
    all.extend((0..words.len()).map(at));
    all.push(0);
    all.extend((words.len()..places.len()).map(at));
    all.push(0);
    /// FP, SIMD and CRC32: what every Pi 4 has. No AES or SHA.
    const ABILITIES: u64 = 1 | 1 << 1 | 1 << 7;
    let facts = [(3, program.parts), (4, 56), (5, program.count), (6, UNIT as u64), (7, 0), (8, 0), (9, program.entry), (11, 1000), (12, 1000), (13, 1000), (14, 1000), (16, ABILITIES), (17, 100), (23, 0), (25, texts_at), (0, 0)];
    all.extend(facts.into_iter().flat_map(|(kind, value)| [kind, value]));
    let sp = (texts_at - 8 * all.len() as u64) & !15;
    space.begin_stack();
    let bytes: Vec<u8> = all.iter().flat_map(|n| n.to_le_bytes()).collect();
    space.write(host, texts_at, &texts).and_then(|()| space.write(host, sp, &bytes)).map_err(|_| Error::Full)?;
    Ok(Registers { sp, pc: program.entry, ..Registers::default() })
}
