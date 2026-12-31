//! From an address of a program to a byte: transparent translation, page tables, what is there. A table in front remembers where pages are,
//! so that most accesses cost one comparison, whatever the MMU does.
//!
//! That table is larger than the 64 entries for data that a real 68040 has, and stricter: also a change of the MMU's registers empties it.

use crate::exceptions::Fault;
use crate::{Bus, Cpu, Done};

/// What a page of physical addresses is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Map {
    /// Plain memory, from this place in [`Cpu::mem`] on.
    Ram(u32),
    /// The same, but writing does nothing.
    Rom(u32),
    /// The bus is asked for every access.
    Bus,
}

/// One for each of 256 pages, three times: for reading, for writing, and for writing where there is code, so that every write has to be looked
/// at. All that for the supervisor, and then for the user.
pub(crate) const WRITE: usize = 256;
pub(crate) const PLAIN: usize = 512;
pub(crate) const USER: usize = 768;
pub(crate) const ENTRIES: usize = 2 * USER;

/// Translated code reads both at once: the page is the lower half.
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct Entry {
    /// The page's address. If there is none, one that never asks here.
    page: u32,
    /// What to add to an address to come to its place in `mem`.
    to: u32,
}

impl Entry {
    /// For this place in the table: a page that has another one, and isn't beside those that have this.
    pub const fn none(place: usize) -> Self {
        Self { page: (place as u32 & 0xFF ^ 0x80) << 12, to: 0 }
    }

    pub fn clear(table: &mut [Self]) {
        table.iter_mut().enumerate().for_each(|(i, e)| *e = Self::none(i));
    }
}

const PAGE: u32 = 0xFFF;

/// Who asks for what.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Space {
    pub user: bool,
    pub code: bool,
}

/// The registers of the memory management.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Mmu {
    pub tc: u32,
    /// Transparent translation of instructions and of data.
    pub itt: [u32; 2],
    pub dtt: [u32; 2],
    pub urp: u32,
    pub srp: u32,
    pub mmusr: u32,
}

/// Of TC.
const ENABLE: u32 = 0x8000;
const LARGE: u32 = 0x4000;
/// Of descriptors.
const WRITE_PROTECTED: u32 = 4;
const USED: u32 = 8;
const MODIFIED: u32 = 0x10;
const SUPERVISOR: u32 = 0x80;
/// Of MMUSR.
const RESIDENT: u32 = 1;
const TRANSPARENT: u32 = 2;
const BUS_ERROR: u32 = 0x800;

impl Mmu {
    pub fn reset(&mut self) {
        self.tc &= !ENABLE;
        self.itt.iter_mut().chain(&mut self.dtt).for_each(|t| *t &= !ENABLE);
    }

    /// The first transparent register that is meant by this address.
    fn transparent(&self, at: u32, space: Space) -> Option<u32> {
        let two = if space.code { &self.itt } else { &self.dtt };
        two.iter().copied().find(|t| {
            let who = match t >> 13 & 3 {
                0 => space.user,
                1 => !space.user,
                _ => true,
            };
            t & ENABLE != 0 && who && (at ^ t) >> 24 & !(t >> 16) & 0xFF == 0
        })
    }
}

/// A number of 1, 2 or 4 bytes (S 0 to 2).
#[inline(always)]
pub(crate) fn get<const S: u8>(mem: &[u8], at: usize) -> Option<u32> {
    let from = mem.get(at..)?;
    Some(match S {
        0 => *from.first()? as u32,
        1 => u16::from_be_bytes(*from.first_chunk()?) as u32,
        _ => u32::from_be_bytes(*from.first_chunk()?),
    })
}

#[inline(always)]
pub(crate) fn put<const S: u8>(mem: &mut [u8], at: usize, value: u32) -> Done {
    let to = mem.get_mut(at..)?;
    match S {
        0 => *to.first_mut()? = value as u8,
        1 => *to.first_chunk_mut()? = (value as u16).to_be_bytes(),
        _ => *to.first_chunk_mut()? = value.to_be_bytes(),
    }
    Some(())
}

impl<B: Bus> Cpu<B> {
    #[inline(always)]
    fn known(&self, at: u32, size: u32, table: usize) -> Option<usize> {
        let entry = self.tlb.get((at >> 12 & 0xFF) as usize + table)?;
        // With the last byte's page: an access over the end of a page has another one than this entry can have.
        (at.wrapping_add(size - 1) & !PAGE == entry.page).then(|| at.wrapping_add(entry.to) as usize)
    }

    #[inline(always)]
    pub(crate) fn load<const S: u8>(&mut self, at: u32) -> Option<u32> {
        match self.known(at, 1 << S, self.user).and_then(|i| get::<S>(&self.mem, i)) {
            Some(v) => Some(v),
            None => self.slow_load(at, S, self.user != 0),
        }
    }

    #[inline(always)]
    pub(crate) fn store<const S: u8>(&mut self, at: u32, value: u32) -> Done {
        match self.known(at, 1 << S, self.user + WRITE).and_then(|i| put::<S>(&mut self.mem, i, value)) {
            Some(()) => Some(()),
            None => self.slow_store(at, S, value, self.user != 0),
        }
    }

    /// The physical address, or [`MMUSR`](Mmu::mmusr) as PTEST would have it.
    pub(crate) fn translate(&mut self, at: u32, write: bool, space: Space) -> Result<u32, u32> {
        if let Some(t) = self.mmu.transparent(at, space) {
            return if write && t & WRITE_PROTECTED != 0 { Err(TRANSPARENT | RESIDENT) } else { Ok(at) };
        }
        if self.mmu.tc & ENABLE == 0 {
            return Ok(at);
        }
        let (status, page) = self.search(at, write, space.user);
        let refused = space.user && status & SUPERVISOR != 0 || write && status & WRITE_PROTECTED != 0;
        if status & RESIDENT == 0 || refused {
            return Err(status);
        }
        let inside = if self.mmu.tc & LARGE != 0 { 0x1FFF } else { 0xFFF };
        Ok(page & !inside | at & inside)
    }

    /// Goes through the tables, and marks what was used in them. The status for MMUSR, and the page's address.
    fn search(&mut self, at: u32, write: bool, user: bool) -> (u32, u32) {
        let large = self.mmu.tc & LARGE != 0;
        let root = if user { self.mmu.urp } else { self.mmu.srp };
        let mut table = root & !0x1FF;
        let mut protected = 0;
        for shift in [25, 18] {
            let place = table | (at >> shift & 0x7F) << 2;
            let Some(entry) = self.descriptor(place) else { return (BUS_ERROR, 0) };
            if entry & 2 == 0 {
                return (0, 0);
            }
            if entry & USED == 0 && self.set_descriptor(place, entry | USED).is_none() {
                return (BUS_ERROR, 0);
            }
            protected |= entry & WRITE_PROTECTED;
            table = entry & if shift == 25 { !0x1FF } else if large { !0x7F } else { !0xFF };
        }
        let mut place = table | if large { (at >> 13 & 0x1F) << 2 } else { (at >> 12 & 0x3F) << 2 };
        let Some(mut entry) = self.descriptor(place) else { return (BUS_ERROR, 0) };
        if entry & 3 == 2 {
            place = entry & !3;
            match self.descriptor(place) {
                Some(e) => entry = e,
                None => return (BUS_ERROR, 0),
            }
        }
        if entry & 1 == 0 {
            return (0, 0);
        }
        protected |= entry & WRITE_PROTECTED;
        let modify = write && protected == 0 && !(user && entry & SUPERVISOR != 0);
        let marked = entry | USED | if modify { MODIFIED } else { 0 };
        if marked != entry && self.set_descriptor(place, marked).is_none() {
            return (BUS_ERROR, 0);
        }
        // Global, user bits, supervisor, cache mode, modified: at the same places in both.
        (marked & 0x7F0 | protected | RESIDENT, marked & !PAGE)
    }

    fn descriptor(&mut self, at: u32) -> Option<u32> {
        match self.bus.map(at >> 12) {
            Map::Ram(to) | Map::Rom(to) => get::<2>(&self.mem, (to + (at & PAGE)) as usize),
            Map::Bus => self.ask(at, 2),
        }
    }

    fn set_descriptor(&mut self, at: u32, value: u32) -> Done {
        self.physical_write(at, 2, value)
    }

    /// PTEST.
    pub(crate) fn test_page(&mut self, at: u32, write: bool, space: Space) {
        self.mmu.mmusr = match self.mmu.transparent(at, space) {
            Some(_) => TRANSPARENT | RESIDENT,
            // Undefined if it is off.
            None if self.mmu.tc & ENABLE == 0 => at & !PAGE | RESIDENT,
            None => {
                let (status, page) = self.search(at, write, space.user);
                if status & RESIDENT != 0 { page | status } else { status }
            }
        };
    }

    /// The same for an access of so many bytes, with the exception if it isn't allowed. `first`: where the whole of it begins.
    pub(crate) fn translate_or_fail(&mut self, at: u32, write: bool, space: Space, bytes: u32, first: u32) -> Option<u32> {
        match self.translate(at, write, space) {
            Ok(real) => Some(real),
            Err(_) => {
                let at = if space.code { at } else { first };
                self.fault = Fault::Access { at, status: Self::status(write, space, bytes) | 0x400 | ((at ^ first) >> 12 != 0 && !space.code) as u16 };
                None
            }
        }
    }

    /// The special status word of the stack frame.
    fn status(write: bool, space: Space, bytes: u32) -> u16 {
        let size = match bytes {
            1 => 1,
            2 => 2,
            16 => 3,
            _ => 0,
        };
        (!write as u16) << 8 | size << 5 | if space.user { 0 } else { 4 } | if space.code { 2 } else { 1 }
    }

    /// A bus error.
    pub(crate) fn no_answer<T>(&mut self, at: u32, write: bool, space: Space, bytes: u32) -> Option<T> {
        self.fault = Fault::Access { at, status: Self::status(write, space, bytes) };
        None
    }

    /// An entry of a page that was just translated.
    fn remember(&mut self, at: u32, to: u32, table: usize) {
        if self.mem.len() >= to as usize + 0x1000 {
            self.tlb[(at >> 12 & 0xFF) as usize + table] = Entry { page: at & !PAGE, to: to.wrapping_sub(at & !PAGE) };
        }
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn slow_load(&mut self, at: u32, size: u8, user: bool) -> Option<u32> {
        let (bytes, space) = (1u32 << size, Space { user, code: false });
        if at & PAGE > 0x1000 - bytes {
            // Both pages first: a fault has to come before anything was read.
            let left = 0x1000 - (at & PAGE);
            let (first, second) = (self.translate_or_fail(at, false, space, bytes, at)?, self.second_page(at, false, space, bytes)?);
            let mut value = 0;
            for i in 0..bytes {
                let real = if i < left { first + i } else { second + i - left };
                value = value << 8 | self.physical_read(real, 0).or_else(|| self.no_answer(at, false, space, bytes))?;
            }
            return Some(value);
        }
        let real = self.translate_or_fail(at, false, space, bytes, at)?;
        if let Map::Ram(to) | Map::Rom(to) = self.bus.map(real >> 12) {
            self.remember(at, to, if user { USER } else { 0 });
        }
        self.physical_read(real, size).or_else(|| self.no_answer(at, false, space, bytes))
    }

    /// The page after the one of this address.
    fn second_page(&mut self, at: u32, write: bool, space: Space, bytes: u32) -> Option<u32> {
        let real = self.translate_or_fail((at | PAGE).wrapping_add(1), write, space, bytes, at);
        if real.is_none()
            && let Fault::Access { status, .. } = &mut self.fault
        {
            // Misaligned: it was the second half.
            *status |= 0x800;
        }
        real
    }

    /// Within a page, at any address.
    fn physical_read(&mut self, at: u32, size: u8) -> Option<u32> {
        match self.bus.map(at >> 12) {
            Map::Ram(to) | Map::Rom(to) => {
                let at = (to + (at & PAGE)) as usize;
                match size {
                    0 => get::<0>(&self.mem, at),
                    1 => get::<1>(&self.mem, at),
                    _ => get::<2>(&self.mem, at),
                }
            }
            Map::Bus => self.ask(at, size),
        }
    }

    /// Devices only see addresses that fit: the others come in parts.
    fn ask(&mut self, at: u32, size: u8) -> Option<u32> {
        let mut read = |at, size| self.bus.read(&mut self.mem, at, size, &mut self.count).map(|v| v & !0 >> (32 - (8 << size)));
        let value = match (size, at & 3) {
            (0, _) | (1, 0 | 2) | (2, 0) => read(at, size),
            (1, _) => read(at, 0).and_then(|a| Some(a << 8 | read(at + 1, 0)?)),
            (_, 2) => read(at, 1).and_then(|a| Some(a << 16 | read(at + 2, 1)?)),
            _ => read(at, 0).and_then(|a| Some(a << 24 | read(at + 1, 1)? << 8 | read(at + 3, 0)?)),
        };
        self.look_after();
        value
    }

    fn tell(&mut self, at: u32, size: u8, value: u32) -> Done {
        let mut write = |at, size, value: u32| self.bus.write(&mut self.mem, at, size, value & !0 >> (32 - (8 << size)), &mut self.count);
        let done = match (size, at & 3) {
            (0, _) | (1, 0 | 2) | (2, 0) => write(at, size, value),
            (1, _) => write(at, 0, value >> 8).and_then(|()| write(at + 1, 0, value)),
            (_, 2) => write(at, 1, value >> 16).and_then(|()| write(at + 2, 1, value)),
            _ => write(at, 0, value >> 24).and_then(|()| write(at + 1, 1, value >> 8)).and_then(|()| write(at + 3, 0, value)),
        };
        self.look_after();
        done
    }

    fn look_after(&mut self) {
        let after = self.bus.after();
        self.set_level(after.level);
        self.away |= after.away;
        if after.away || self.interrupts() {
            self.stop = true;
        }
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn slow_store(&mut self, at: u32, size: u8, value: u32, user: bool) -> Done {
        let (bytes, space) = (1u32 << size, Space { user, code: false });
        let beside = if user { USER + PLAIN } else { PLAIN };
        if let Some(place) = self.known(at, bytes, beside) {
            return self.write_plain(place as u32, size, value);
        }
        if at & PAGE > 0x1000 - bytes {
            let left = 0x1000 - (at & PAGE);
            let (first, second) = (self.translate_or_fail(at, true, space, bytes, at)?, self.second_page(at, true, space, bytes)?);
            for i in 0..bytes {
                let real = if i < left { first + i } else { second + i - left };
                self.physical_write(real, 0, value >> (8 * (bytes - 1 - i))).or_else(|| self.no_answer(at, true, space, bytes))?;
            }
            return Some(());
        }
        let real = self.translate_or_fail(at, true, space, bytes, at)?;
        if let Map::Ram(to) = self.bus.map(real >> 12) {
            let table = if user { USER + WRITE } else { WRITE };
            self.remember(at, to, if self.code.page_has_code(to >> 12) { beside } else { table });
        }
        self.physical_write(real, size, value).or_else(|| self.no_answer(at, true, space, bytes))
    }

    /// In `mem`, within a page, where there may be code. Only what is another value than before changes a program.
    fn write_plain(&mut self, at: u32, size: u8, value: u32) -> Done {
        let (place, bytes) = (at as usize, 1 << size);
        if self.code.is_code(at, bytes) {
            let old = match size {
                0 => get::<0>(&self.mem, place)? ^ value & 0xFF,
                1 => get::<1>(&self.mem, place)? ^ value & 0xFFFF,
                _ => get::<2>(&self.mem, place)? ^ value,
            };
            if old != 0 {
                self.code.note(at, bytes);
                self.stop = true;
            }
        }
        match size {
            0 => put::<0>(&mut self.mem, place, value),
            1 => put::<1>(&mut self.mem, place, value),
            _ => put::<2>(&mut self.mem, place, value),
        }
    }

    /// Within a page.
    fn physical_write(&mut self, at: u32, size: u8, value: u32) -> Done {
        match self.bus.map(at >> 12) {
            Map::Ram(to) => self.write_plain(to + (at & PAGE), size, value),
            Map::Rom(_) => Some(()),
            Map::Bus => self.tell(at, size, value),
        }
    }

    /// MOVES, by the function code: 0, 3, 4 and 7 are physical addresses.
    pub(crate) fn load_space(&mut self, at: u32, size: u8, space: u32) -> Option<u32> {
        if matches!(space, 0 | 3 | 4 | 7) {
            let read = |c: &mut Self| if at & PAGE > 0x1000 - (1 << size) { (0..1 << size).try_fold(0, |v, i| Some(v << 8 | c.physical_read(at.wrapping_add(i), 0)?)) } else { c.physical_read(at, size) };
            return read(self).or_else(|| self.no_space(at, false, size, space));
        }
        self.slow_load(at, size, space & 4 == 0)
    }

    pub(crate) fn store_space(&mut self, at: u32, size: u8, value: u32, space: u32) -> Done {
        if matches!(space, 0 | 3 | 4 | 7) {
            let bytes = 1u32 << size;
            let write = |c: &mut Self| if at & PAGE > 0x1000 - bytes { (0..bytes).try_for_each(|i| c.physical_write(at.wrapping_add(i), 0, value >> (8 * (bytes - 1 - i)))) } else { c.physical_write(at, size, value) };
            return write(self).or_else(|| self.no_space(at, true, size, space));
        }
        self.slow_store(at, size, value, space & 4 == 0)
    }

    fn no_space<T>(&mut self, at: u32, write: bool, size: u8, space: u32) -> Option<T> {
        self.no_answer::<()>(at, write, Space { user: true, code: false }, 1 << size);
        if let Fault::Access { status, .. } = &mut self.fault {
            // Another kind of transfer, with the code as it is.
            *status = *status & !7 | 0x10 | space as u16;
        }
        None
    }

    /// Whether this may be written, for what reads first and holds the bus until it has written.
    pub(crate) fn may_store(&mut self, at: u32, bytes: u32) -> Done {
        let space = Space { user: self.user != 0, code: false };
        let mut held = self.translate_or_fail(at, true, space, bytes, at).map(|_| ());
        if held.is_some() && at & PAGE > 0x1000 - bytes {
            held = self.second_page(at, true, space, bytes).map(|_| ());
        }
        if held.is_none()
            && let Fault::Access { status, .. } = &mut self.fault
        {
            *status |= 0x200;
        }
        held
    }

    /// Somebody else than the processor has written there (a disk's DMA): `at` in [`Cpu::mem`].
    pub fn changed(&mut self, at: u32, bytes: u32) {
        let end = at.saturating_add(bytes).min(self.mem.len() as u32);
        let mut from = at;
        while from < end {
            let to = end.min((from | PAGE) + 1);
            if self.code.page_has_code(from >> 12) {
                self.code.note(from, to - from);
            }
            from = to;
        }
    }

    /// Whatever is known of the page at this address, also if it has 8 KB.
    pub(crate) fn forget_page(&mut self, at: u32) {
        let n = (at >> 12 & 0xFE) as usize;
        (0..ENTRIES).step_by(WRITE).flat_map(|table| [table + n, table + n + 1]).for_each(|i| self.tlb[i] = Entry::none(i));
    }

    /// Code was decoded in this page of `mem`: every write to it has to be seen from now on.
    pub(crate) fn forget_writes(&mut self, page: u32) {
        for table in [WRITE, USER + WRITE] {
            let table = &mut self.tlb[table..][..WRITE];
            table.iter_mut().enumerate().filter(|(_, e)| e.page.wrapping_add(e.to) >> 12 == page).for_each(|(i, e)| *e = Entry::none(i));
        }
    }
}
