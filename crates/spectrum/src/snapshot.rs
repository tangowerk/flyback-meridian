//! Snapshots: the whole machine as another emulator has written it down, Z80 in three versions and SNA in two.
//!
//! As the references for both formats of the World of Spectrum FAQ have them.

use alloc::{boxed::Box, format, string::String, vec, vec::Vec};

use flyback_z80::Z80;

use crate::Model;

const PAGE: usize = 0x4000;
pub const RAM: usize = 8 * PAGE;

/// Which joystick somebody has set for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stick {
    Cursor,
    Kempston,
    /// Both of Sinclair's: the keys 6 to 0, and 1 to 5.
    Sinclair,
    Sinclair2,
}

#[derive(Clone)]
pub struct Snapshot {
    pub model: Model,
    /// The one it was made on, if that isn't one of the two.
    pub other: Option<&'static str>,
    pub cpu: Z80,
    /// Eight banks, of which a 48K has 5, 2 and 0.
    pub ram: Box<[u8]>,
    pub border: u8,
    /// What was last sent to port 7FFD.
    pub paging: u8,
    pub sound: Option<([u8; 16], u8)>,
    /// Clocks since the last interrupt.
    pub now: i32,
    pub issue2: bool,
    pub stick: Option<Stick>,
}

/// Of a file with this ending.
pub fn open(data: &[u8], is_sna: bool) -> Result<Snapshot, String> {
    if is_sna { sna(data) } else { z80(data) }.ok_or_else(|| format!("this {} file is damaged", if is_sna { "SNA" } else { "Z80" }))?
}

fn word(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn swapped(data: &[u8], at: usize) -> [u8; 2] {
    [data[at + 1], data[at]]
}

/// `None`: it is damaged.
fn z80(data: &[u8]) -> Option<Result<Snapshot, String>> {
    let head = data.first_chunk::<30>()?;
    let flags = if head[12] == 0xFF { 1 } else { head[12] };
    let mut cpu = Z80 {
        a: head[0], f: head[1], ix: word(head, 25), iy: word(head, 23), sp: word(head, 8), pc: word(head, 6), i: head[10], refresh: head[11] & 0x7F | flags << 7,
        other: [u16::from_be_bytes([head[21], head[22]]), word(head, 15), word(head, 17), word(head, 19)], iff1: head[27] != 0, iff2: head[28] != 0, mode: (head[29] & 3).min(2), ..Z80::default()
    };
    let [[b, c], [d, e], [h, l]] = [swapped(head, 2), swapped(head, 13), swapped(head, 4)];
    cpu.r = [b, c, d, e, h, l];
    let stick = Some([Stick::Cursor, Stick::Kempston, Stick::Sinclair2, Stick::Sinclair][head[29] as usize >> 6]);
    let mut new = Snapshot { model: Model::K48, other: None, cpu, ram: vec![0; RAM].into(), border: flags >> 1 & 7, paging: 0, sound: None, now: 0, issue2: head[29] & 4 != 0, stick };
    if new.cpu.pc != 0 {
        let rest = &data[30..];
        let all = if flags & 0x20 != 0 { unpack(rest, 3 * PAGE)? } else { Vec::from(rest.get(..3 * PAGE)?) };
        put48(&mut new.ram, &all);
        return Some(Ok(new));
    }
    let size = word(data.get(..32)?, 30) as usize;
    let more = data.get(32..32 + size)?;
    if size < 23 {
        return None;
    }
    new.cpu.pc = word(more, 0);
    let (is_old, changed) = (size == 23, more[5] & 0x80 != 0);
    let (is_128, other) = match more[2] {
        0 | 1 => (false, changed.then_some("16K")),
        3 if is_old => (true, None),
        3 => (false, None),
        4..=6 | 12 => (true, None),
        7 | 8 => (true, Some("+3")),
        9 => (true, Some("Pentagon")),
        13 => (true, Some("+2A")),
        // Most of them don't need what it has beside a 48K.
        2 => (false, Some("48K with SamRam")),
        n => {
            let of = match n {
                10 => "a Scorpion",
                11 => "a Didaktik",
                14 | 15 | 128 => "a Timex",
                _ => "a machine that isn't known here",
            };
            return Some(Err(format!("it was made on {of}, which isn't supported")));
        }
    };
    (new.model, new.other) = (if is_128 { Model::K128 } else { Model::K48 }, other);
    if is_128 {
        new.paging = more[3];
    }
    // Also a 48K may have had one beside it, which nobody here has.
    if is_128 {
        new.sound = Some((core::array::from_fn(|i| more[7 + i]), more[6]));
    }
    if size >= 26 {
        // It counts down within a quarter of a picture.
        let quarter = new.model.timing().picture() / 4;
        let (low, high) = (word(more, 23) as i32, more[25] as i32);
        new.now = (((high + 1) & 3) * quarter + (quarter - 1 - low).max(0)) % new.model.timing().picture();
    }
    let mut rest = &data[32 + size..];
    let mut seen = 0u16;
    while let Some((head, after)) = rest.split_first_chunk::<3>() {
        let size = u16::from_le_bytes([head[0], head[1]]) as usize;
        let (packed, next) = if size == 0xFFFF { (after.get(..PAGE)?, after.get(PAGE..)?) } else { (after.get(..size)?, after.get(size..)?) };
        rest = next;
        let bank = match (is_128, head[2]) {
            (true, n @ 3..=10) => n as usize - 3,
            (false, 4) => 2,
            (false, 5) => 0,
            (false, 8) => 5,
            // ROMs, which everybody has.
            _ => continue,
        };
        let page = if size == 0xFFFF { Vec::from(packed) } else { unpack(packed, PAGE)? };
        new.ram[bank * PAGE..][..PAGE].copy_from_slice(&page);
        seen |= 1 << bank;
    }
    // A 16K has one of them only.
    let needs = if is_128 { 0xFF } else if changed { 0x20 } else { 0x25 };
    (seen & needs == needs).then_some(Ok(new))
}

/// ED ED, how often, and what. `None`: it is too short.
fn unpack(data: &[u8], size: usize) -> Option<Vec<u8>> {
    let (mut out, mut at) = (Vec::with_capacity(size), 0);
    while out.len() < size {
        match *data.get(at..)? {
            [0xED, 0xED, count, what, ..] => {
                out.resize((out.len() + count as usize).min(size), what);
                at += 4;
            }
            [one, ..] => {
                out.push(one);
                at += 1;
            }
            [] => return None,
        }
    }
    Some(out)
}

fn put48(ram: &mut [u8], all: &[u8]) {
    for (bank, from) in [5, 2, 0].into_iter().zip(all.as_chunks::<PAGE>().0) {
        ram[bank * PAGE..][..PAGE].copy_from_slice(from);
    }
}

fn sna(data: &[u8]) -> Option<Result<Snapshot, String>> {
    const HEAD: usize = 27;
    const SMALL: usize = HEAD + 3 * PAGE;
    let head = data.first_chunk::<HEAD>()?;
    let is_128 = data.len() > SMALL;
    let all = data.get(HEAD..SMALL)?;
    let interrupts = head[19] & 4 != 0;
    let mut cpu = Z80 {
        i: head[0], other: [word(head, 7), word(head, 5), word(head, 3), word(head, 1)], iy: word(head, 15), ix: word(head, 17), iff1: interrupts, iff2: interrupts, refresh: head[20], f: head[21], a: head[22], sp: word(head, 23),
        mode: (head[25] & 3).min(2), ..Z80::default()
    };
    let [[h, l], [d, e], [b, c]] = [swapped(head, 9), swapped(head, 11), swapped(head, 13)];
    cpu.r = [b, c, d, e, h, l];
    let mut new = Snapshot { model: Model::K48, other: None, cpu, ram: vec![0; RAM].into(), border: head[26] & 7, paging: 0, sound: None, now: 0, issue2: false, stick: None };
    if !is_128 {
        put48(&mut new.ram, all);
        // Where it goes on is on its stack.
        let at = (new.cpu.sp as usize).checked_sub(PAGE).filter(|at| at + 2 <= all.len())?;
        new.cpu.pc = word(all, at);
        new.cpu.sp = new.cpu.sp.wrapping_add(2);
        return Some(Ok(new));
    }
    let more = data.get(SMALL..SMALL + 4)?;
    (new.model, new.cpu.pc, new.paging) = (Model::K128, word(more, 0), more[2]);
    let paged = new.paging as usize & 7;
    for (bank, from) in [5, 2, paged].into_iter().zip(all.as_chunks::<PAGE>().0) {
        new.ram[bank * PAGE..][..PAGE].copy_from_slice(from);
    }
    let mut rest = data[SMALL + 4..].as_chunks::<PAGE>().0.iter();
    for bank in (0..8).filter(|b| ![5, 2, paged].contains(b)) {
        new.ram[bank * PAGE..][..PAGE].copy_from_slice(rest.next()?);
    }
    Some(Ok(new))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_bytes() {
        assert_eq!(unpack(&[1, 0xED, 0xED, 5, 7, 0xED, 0, 2], 9), Some(vec![1, 7, 7, 7, 7, 7, 0xED, 0, 2]));
        assert_eq!(unpack(&[0xED, 0xED, 200, 7], 9), Some(vec![7; 9]));
        assert_eq!((unpack(&[1, 2], 3), unpack(&[0xED, 0xED, 0], 4)), (None, None));
    }
}
