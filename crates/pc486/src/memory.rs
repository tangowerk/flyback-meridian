//! From an address of a program to a byte: segment, page, what is there. A table in front remembers where pages are, so that most
//! accesses cost two comparisons.

use crate::bytes::{get, put};
use crate::segments::{SS, Segment};
use crate::{Bus, Cpu, Done, PG, WP};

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

/// One for each of 256 pages: reading and writing, supervisor and user.
pub(crate) const PLAIN: usize = 1024;
/// And twice more: pages with code, where every write has to be looked at.
pub(crate) const ENTRIES: usize = PLAIN + 512;
pub(crate) const USER: usize = 512;
pub(crate) const WRITE: usize = 256;

#[derive(Clone, Copy)]
#[repr(C, align(8))]
pub(crate) struct Entry {
    /// The page's address, or 1, which none has.
    page: u32,
    /// What to add to an address to come to its place in `mem`.
    to: u32,
}

impl Entry {
    pub const NONE: Self = Self { page: 1, to: 0 };
}

const PAGE: u32 = 0xFFF;

impl<B: Bus> Cpu<B> {
    #[inline(always)]
    fn known(&self, linear: u32, size: u32, table: usize) -> Option<usize> {
        let entry = self.tlb[((linear >> 12 & 0xFF) as usize + table) & (PLAIN - 1)];
        // With the last byte's page: an access over the end of a page has another one than this entry can have.
        (linear.wrapping_add(size - 1) & !PAGE == entry.page).then(|| linear.wrapping_add(entry.to) as usize)
    }

    /// Reads 1, 2 or 4 bytes (S 0 to 2).
    #[inline(always)]
    pub(crate) fn load<const S: u8>(&mut self, seg: u8, offset: u32) -> Option<u32> {
        let s = &self.seg[(seg & 7) as usize];
        if offset >= s.readable {
            self.check(seg, offset, 1 << S, false)?;
        }
        let linear = self.seg[(seg & 7) as usize].base.wrapping_add(offset);
        match self.known(linear, 1 << S, self.user) {
            Some(at) => get::<S>(&self.mem, at),
            None => self.slow_load(linear, S, self.user),
        }
    }

    #[inline(always)]
    pub(crate) fn store<const S: u8>(&mut self, seg: u8, offset: u32, value: u32) -> Done {
        let s = &self.seg[(seg & 7) as usize];
        if offset >= s.writable {
            self.check(seg, offset, 1 << S, true)?;
        }
        let linear = self.seg[(seg & 7) as usize].base.wrapping_add(offset);
        match self.known(linear, 1 << S, self.user + WRITE) {
            Some(at) => put::<S>(&mut self.mem, at, value),
            None => self.slow_store(linear, S, value, self.user),
        }
    }

    /// The usual case of a load alone, for [`crate::ops::quick`]: `None` is no error, only not that easy.
    #[inline(always)]
    pub(crate) fn quick_load<const S: u8>(&self, seg: u8, offset: u32) -> Option<u32> {
        let s = &self.seg[(seg & 7) as usize];
        if offset >= s.readable {
            return None;
        }
        get::<S>(&self.mem, self.known(s.base.wrapping_add(offset), 1 << S, self.user)?)
    }

    /// Where in `mem` something may simply be written.
    #[inline(always)]
    pub(crate) fn quick_place<const S: u8>(&self, seg: u8, offset: u32) -> Option<usize> {
        let s = &self.seg[(seg & 7) as usize];
        if offset >= s.writable {
            return None;
        }
        self.known(s.base.wrapping_add(offset), 1 << S, self.user + WRITE)
    }

    /// Q: the quick way or none.
    #[inline(always)]
    pub(crate) fn load_by<const S: u8, const Q: bool>(&mut self, seg: u8, offset: u32) -> Option<u32> {
        if Q { self.quick_load::<S>(seg, offset) } else { self.load::<S>(seg, offset) }
    }

    #[inline(always)]
    pub(crate) fn store_by<const S: u8, const Q: bool>(&mut self, seg: u8, offset: u32, value: u32) -> Done {
        if Q {
            let at = self.quick_place::<S>(seg, offset)?;
            return put::<S>(&mut self.mem, at, value);
        }
        self.store::<S>(seg, offset, value)
    }

    /// Whether this may be written: before the first of several steps.
    pub(crate) fn may_store(&mut self, seg: u8, offset: u32, bytes: u32) -> Done {
        self.check(seg, offset, bytes, true)?;
        let linear = self.seg[(seg & 7) as usize].base.wrapping_add(offset);
        self.translate(linear, true, self.user != 0)?;
        self.translate(linear.wrapping_add(bytes - 1), true, self.user != 0)?;
        Some(())
    }

    /// The bounds of a segment, exactly.
    #[cold]
    #[inline(never)]
    pub(crate) fn check(&mut self, seg: u8, offset: u32, bytes: u32, write: bool) -> Done {
        let s = self.seg[(seg & 7) as usize];
        if s.holds(offset, bytes) && if write { s.may_write() } else { s.may_read() } {
            return Some(());
        }
        let vector = if seg as usize & 7 == SS { 12 } else { 13 };
        self.fail(vector, Some(0))
    }

    /// The physical address, or the page fault.
    pub(crate) fn translate(&mut self, linear: u32, write: bool, user: bool) -> Option<u32> {
        if self.cr0 & PG == 0 {
            return Some(linear & self.a20);
        }
        const PRESENT: u32 = 1;
        const WRITABLE: u32 = 2;
        const FOR_USERS: u32 = 4;
        const ACCESSED: u32 = 0x20;
        const DIRTY: u32 = 0x40;
        let at = (self.cr3 & !PAGE) + (linear >> 22 << 2);
        let directory = self.physical_load(at);
        let mut present = directory & PRESENT != 0;
        let (mut entry, mut entry_at) = (0, 0);
        if present {
            entry_at = (directory & !PAGE) + (linear >> 10 & 0xFFC);
            entry = self.physical_load(entry_at);
            present = entry & PRESENT != 0;
        }
        let both = directory & entry;
        let refused = user && both & FOR_USERS == 0 || write && both & WRITABLE == 0 && (user || self.cr0 & WP != 0);
        if !present || refused {
            self.cr2 = linear;
            return self.fail(14, Some(present as u16 | (write as u16) << 1 | (user as u16) << 2));
        }
        if directory & ACCESSED == 0 {
            self.physical_store(at, directory | ACCESSED);
        }
        let used = entry | ACCESSED | if write { DIRTY } else { 0 };
        if used != entry {
            self.physical_store(entry_at, used);
        }
        Some((entry & !PAGE | linear & PAGE) & self.a20)
    }

    fn physical_load(&mut self, at: u32) -> u32 {
        match self.bus.map(at >> 12) {
            Map::Ram(to) | Map::Rom(to) => get::<2>(&self.mem, (to + (at & PAGE)) as usize).unwrap_or(!0),
            Map::Bus => {
                self.touched = true;
                self.bus.read(&mut self.mem, at, 2, &mut self.count)
            }
        }
    }

    fn physical_store(&mut self, at: u32, value: u32) {
        self.touched = true;
        if let Map::Ram(to) = self.bus.map(at >> 12) {
            let _ = put::<2>(&mut self.mem, (to + (at & PAGE)) as usize, value);
        }
    }

    /// An entry of a page that was just translated. For writing only plain memory without decoded code gets one.
    fn remember(&mut self, linear: u32, to: u32, table: usize) {
        if self.mem.len() >= to as usize + 0x1000 {
            self.tlb[(linear >> 12 & 0xFF) as usize + table] = Entry { page: linear & !PAGE, to: to.wrapping_sub(linear & !PAGE) };
        }
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn slow_load(&mut self, linear: u32, size: u8, user: usize) -> Option<u32> {
        let bytes = 1u32 << size;
        if linear & PAGE > 0x1000 - bytes {
            // Both pages first: a fault has to come before anything was read.
            let (first, second) = (self.translate(linear, false, user != 0)?, self.translate((linear | PAGE).wrapping_add(1), false, user != 0)?);
            let left = 0x1000 - (linear & PAGE);
            return Some((0..bytes).map(|i| self.physical_byte(if i < left { first + i } else { second + i - left }) << (8 * i)).sum());
        }
        let at = self.translate(linear, false, user != 0)?;
        match self.bus.map(at >> 12) {
            Map::Ram(to) | Map::Rom(to) => {
                self.remember(linear, to, user);
                let at = (to + (at & PAGE)) as usize;
                Some(match size {
                    0 => get::<0>(&self.mem, at),
                    1 => get::<1>(&self.mem, at),
                    _ => get::<2>(&self.mem, at),
                }
                .unwrap_or(!0))
            }
            Map::Bus => {
                self.touched = true;
                Some(self.bus.read(&mut self.mem, at, size, &mut self.count) & !0 >> (32 - 8 * bytes))
            }
        }
    }

    pub(crate) fn physical_byte(&mut self, at: u32) -> u32 {
        match self.bus.map(at >> 12) {
            Map::Ram(to) | Map::Rom(to) => self.mem.get((to + (at & PAGE)) as usize).copied().unwrap_or(0xFF) as u32,
            Map::Bus => {
                self.touched = true;
                self.bus.read(&mut self.mem, at, 0, &mut self.count) & 0xFF
            }
        }
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn slow_store(&mut self, linear: u32, size: u8, value: u32, user: usize) -> Done {
        let bytes = 1u32 << size;
        let watched = self.tlb[PLAIN + user / 2 + (linear >> 12 & 0xFF) as usize];
        if linear.wrapping_add(bytes - 1) & !PAGE == watched.page {
            let at = linear.wrapping_add(watched.to);
            if self.blocks.is_surely_plain(at, bytes) && !self.watching {
                let _ = match size {
                    0 => put::<0>(&mut self.mem, at as usize, value),
                    1 => put::<1>(&mut self.mem, at as usize, value),
                    _ => put::<2>(&mut self.mem, at as usize, value),
                };
            } else {
                self.write_plain(at, size, value);
            }
            return Some(());
        }
        if linear & PAGE > 0x1000 - bytes {
            let (first, second) = (self.translate(linear, true, user != 0)?, self.translate((linear | PAGE).wrapping_add(1), true, user != 0)?);
            let left = 0x1000 - (linear & PAGE);
            for i in 0..bytes {
                self.physical_write(if i < left { first + i } else { second + i - left }, 0, value >> (8 * i) & 0xFF);
            }
            return Some(());
        }
        let at = self.translate(linear, true, user != 0)?;
        if let Map::Ram(to) = self.bus.map(at >> 12)
            && !self.watching
        {
            self.remember(linear, to, if self.blocks.page_has_code(to >> 12) { PLAIN + user / 2 } else { user + WRITE });
        }
        self.physical_write(at, size, value);
        Some(())
    }

    /// In `mem`, within a page, where there may be code. Only what is another value than before changes a program.
    fn write_plain(&mut self, at: u32, size: u8, value: u32) {
        if self.watching {
            self.note(at, 1 << size);
        }
        let place = at as usize..at as usize + (1 << size);
        let changes = self.blocks.is_code(at, 1 << size) && self.mem.get(place) != value.to_le_bytes().get(..1 << size);
        let to = at;
        let at = at as usize;
        let _ = match size {
            0 => put::<0>(&mut self.mem, at, value),
            1 => put::<1>(&mut self.mem, at, value),
            _ => put::<2>(&mut self.mem, at, value),
        };
        if changes {
            self.blocks.written(&self.mem, to, 1 << size);
        }
    }

    /// Within a page.
    fn physical_write(&mut self, at: u32, size: u8, value: u32) {
        match self.bus.map(at >> 12) {
            Map::Ram(to) => {
                self.write_plain(to + (at & PAGE), size, value);
            }
            Map::Rom(_) => {}
            Map::Bus => {
                self.touched = true;
                self.bus.write(&mut self.mem, at, size, value, &mut self.count);
            }
        }
    }

    /// Somebody else than the processor has written there (a disk's DMA): `at` in [`Cpu::mem`]. Before that, [`Cpu::wake`].
    pub fn changed(&mut self, at: u32, bytes: u32) {
        self.wake();
        self.touched = true;
        self.blocks.written(&self.mem, at, bytes);
    }

    /// Every write is seen from now on.
    pub(crate) fn see_writes(&mut self) {
        self.tlb[..PLAIN].as_chunks_mut::<WRITE>().0.iter_mut().skip(1).step_by(2).flatten().for_each(|e| *e = Entry::NONE);
        // Translated code writes beside code by itself.
        self.tlb[PLAIN..].fill(Entry::NONE);
    }

    /// Code was decoded in this page: every write to it has to be seen from now on.
    pub(crate) fn forget_writes(&mut self, page: u32) {
        for e in self.tlb[..PLAIN].as_chunks_mut::<WRITE>().0.iter_mut().skip(1).step_by(2).flatten() {
            if e.page != 1 && e.page.wrapping_add(e.to) >> 12 == page {
                *e = Entry::NONE;
            }
        }
    }

    /// Plain memory from here to the end of the page: where, and how many bytes. For many bytes at once.
    #[inline(always)]
    pub(crate) fn plain(&self, seg: u8, offset: u32, write: bool) -> Option<(usize, u32)> {
        let s = &self.seg[(seg & 7) as usize];
        let end = if write { s.writable } else { s.readable };
        let linear = s.base.wrapping_add(offset);
        let at = self.known(linear, 1, self.user + if write { WRITE } else { 0 })?;
        Some((at, end.saturating_sub(offset).min(0x1000 - (linear & PAGE))))
    }

    /// On a stack that was looked at, for who will use it.
    pub(crate) fn push_at<const S: u8>(&mut self, linear: u32, value: u32, user: usize) -> Done {
        match self.known(linear, 1 << S, user + WRITE) {
            Some(at) => put::<S>(&mut self.mem, at, value),
            None => self.slow_store(linear, S, value, user),
        }
    }

    /// What the processor reads for itself: tables, tasks. No segment, and no privilege is asked.
    pub(crate) fn system_load<const S: u8>(&mut self, linear: u32) -> Option<u32> {
        match self.known(linear, 1 << S, 0) {
            Some(at) => get::<S>(&self.mem, at),
            None => self.slow_load(linear, S, 0),
        }
    }

    /// Eight bytes, if that is easy.
    #[inline(always)]
    pub(crate) fn quick_pair(&self, linear: u32) -> Option<(u32, u32)> {
        let at = self.known(linear, 8, 0)?;
        Some((get::<2>(&self.mem, at)?, get::<2>(&self.mem, at + 4)?))
    }

    pub(crate) fn system_store<const S: u8>(&mut self, linear: u32, value: u32) -> Done {
        match self.known(linear, 1 << S, WRITE) {
            Some(at) => put::<S>(&mut self.mem, at, value),
            None => self.slow_store(linear, S, value, 0),
        }
    }

    // The stack.

    #[inline(always)]
    pub(crate) fn set_sp(&mut self, value: u32) {
        self.r[4] = self.r[4] & !self.stack | value & self.stack;
    }

    /// S: 1 or 2.
    #[inline(always)]
    pub(crate) fn push_by<const S: u8, const Q: bool>(&mut self, value: u32) -> Done {
        let sp = self.r[4].wrapping_sub(1 << S) & self.stack;
        self.store_by::<S, Q>(SS as u8, sp, value)?;
        self.set_sp(sp);
        Some(())
    }

    #[inline(always)]
    pub(crate) fn pop_by<const S: u8, const Q: bool>(&mut self) -> Option<u32> {
        let value = self.load_by::<S, Q>(SS as u8, self.r[4] & self.stack)?;
        self.set_sp(self.r[4].wrapping_add(1 << S));
        Some(value)
    }

    pub(crate) fn push<const S: u8>(&mut self, value: u32) -> Done {
        self.push_by::<S, false>(value)
    }

    pub(crate) fn pop<const S: u8>(&mut self) -> Option<u32> {
        self.pop_by::<S, false>()
    }

    /// `n` values above the top.
    pub(crate) fn peek<const S: u8>(&mut self, n: u32) -> Option<u32> {
        self.load::<S>(SS as u8, self.r[4].wrapping_add(n << S) & self.stack)
    }

    pub(crate) fn set_segment(&mut self, i: usize, s: Segment) {
        self.seg[i] = s;
        if i == SS {
            self.stack = if s.big() { !0 } else { 0xFFFF };
        }
        self.see_flat_one(i);
    }
}
