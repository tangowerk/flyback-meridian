//! What the linker makes of a program, on the PC: its code, constants and data, if they lie where `Plan` wants them.

use crate::{BASE, BLOCK, Parts};

const LOADED: u32 = 1;
const EXECUTE: u32 = 1;
const WRITE: u32 = 2;

fn number(file: &[u8], at: usize, len: usize) -> Option<usize> {
    let mut bytes = [0; 8];
    bytes[..len].copy_from_slice(file.get(at..at.checked_add(len)?)?);
    usize::try_from(u64::from_le_bytes(bytes)).ok()
}

/// Fills in the program's parts. `Err`: why it can't be an app.
pub fn parts<'a>(elf: &'a [u8], rest: Parts<'a>) -> Result<Parts<'a>, &'static str> {
    const SHORT: &str = "the file ends too early";
    const AARCH64: usize = 183;
    if !elf.starts_with(b"\x7fELF\x02\x01") || number(elf, 18, 2) != Some(AARCH64) {
        return Err("not a program for 64 bit ARM");
    }
    let get = |at, len| number(elf, at, len).ok_or(SHORT);
    let (entry, table, size, count) = (get(24, 8)?, get(32, 8)?, get(54, 2)?, get(56, 2)?);
    let mut parts = Parts { code: &[], constants: &[], data: &[], zeros: 0, ..rest };
    let mut at = BASE;
    // Code, constants, data, in this order.
    let mut last = 0;
    for i in 0..count {
        let head = table.checked_add(i * size).ok_or(SHORT)?;
        let (kind, flags, from) = (get(head, 4)? as u32, get(head + 4, 4)? as u32, get(head + 8, 8)?);
        let (address, len, all) = (get(head + 16, 8)?, get(head + 32, 8)?, get(head + 40, 8)?);
        if kind != LOADED || all == 0 {
            continue;
        }
        let bytes = from.checked_add(len).and_then(|end| elf.get(from..end)).ok_or(SHORT)?;
        let (place, part) = match (flags & EXECUTE != 0, flags & WRITE != 0) {
            (true, true) => return Err("code that can be written to"),
            (true, false) => (1, &mut parts.code),
            (false, false) => (2, &mut parts.constants),
            (false, true) => (3, &mut parts.data),
        };
        if place <= last {
            return Err("more than one piece of code, constants or data, or not in this order");
        }
        if address != at {
            return Err("a part isn't at the beginning of its block");
        }
        let zeros = all.checked_sub(len).ok_or("a part that is larger in the file than in memory")?;
        if zeros > 0 && place != 3 {
            return Err("zeros that aren't data");
        }
        (last, *part) = (place, bytes);
        parts.zeros = zeros;
        at = address.checked_add(all).and_then(|end| end.checked_next_multiple_of(BLOCK)).ok_or("too large")?;
    }
    parts.entry = entry.checked_sub(BASE).filter(|e| *e < parts.code.len()).ok_or("it doesn't begin in its code")?;
    Ok(parts)
}
