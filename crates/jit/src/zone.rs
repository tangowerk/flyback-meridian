//! Memory that code is put into and run from.

use crate::Asm;

/// Code from its beginning on; numbers that code looks up, and that change, from its end down: far away from each other, as they are in
/// different caches. Only emptied as a whole.
pub struct Zone {
    start: *mut u32,
    words: usize,
    used: usize,
    data: usize,
}

#[expect(unsafe_code, reason = "it is the only owner of its memory")]
// SAFETY: as a `Vec` would be.
unsafe impl Send for Zone {}

impl Zone {
    /// # Safety
    /// This memory is nobody else's from now on, for as long as code from it may run; it can be written and run where it is used, and is
    /// aligned to 16 bytes.
    #[expect(unsafe_code, reason = "see above")]
    pub const unsafe fn new(start: *mut u32, words: usize) -> Self {
        // Data is on borders of 16 bytes.
        let words = words / 4 * 4;
        Self { start, words, used: 0, data: 0 }
    }

    /// For programs that run on Linux, as the tests do.
    #[cfg(all(target_arch = "aarch64", target_os = "linux"))]
    #[expect(unsafe_code, reason = "asks the system itself")]
    pub fn of_linux(words: usize) -> Self {
        const MMAP: usize = 222;
        const READ_WRITE_RUN: usize = 7;
        const PRIVATE_NEW: usize = 0x22;
        let at: isize;
        // SAFETY: only new memory, which nobody else knows of.
        unsafe {
            core::arch::asm!("svc 0", in("x8") MMAP, inlateout("x0") 0usize => at, in("x1") words * 4, in("x2") READ_WRITE_RUN, in("x3") PRIVATE_NEW, in("x4") -1isize, in("x5") 0, options(nostack));
            assert!(at > 0, "no memory: {at}");
            Self::new(at as *mut u32, words)
        }
    }

    pub fn clear(&mut self) {
        (self.used, self.data) = (0, 0);
    }

    /// In words, without data.
    pub fn used(&self) -> usize {
        self.used
    }

    pub fn holds(&self, address: usize) -> bool {
        (self.start as usize..self.start as usize + self.words * 4).contains(&address)
    }

    /// Where the next code will be, if there is room for so many words.
    pub fn next(&self, words: usize) -> Option<usize> {
        (self.used + words <= self.words - self.data).then(|| self.start as usize + self.used * 4)
    }

    /// Puts it there, ready to run. All labels must have their places.
    pub fn put(&mut self, code: &Asm) -> Option<usize> {
        let words = code.words();
        let at = self.next(words.len())?;
        #[expect(unsafe_code, reason = "see above")]
        // SAFETY: inside the zone, which is ours alone, and behind everything that may run already.
        unsafe {
            self.start.add(self.used).copy_from_nonoverlapping(words.as_ptr(), words.len());
        }
        ready(at, words.len() * 4);
        // Blocks begin where the processor fetches from.
        self.used = (self.used + words.len()).next_multiple_of(4).min(self.words - self.data);
        Some(at)
    }

    /// Room for so many numbers of eight bytes, all 0.
    pub fn data(&mut self, count: usize) -> Option<usize> {
        let words = (self.data + 2 * count).next_multiple_of(4);
        if self.used + words > self.words {
            return None;
        }
        self.data = words;
        let at = self.start as usize + (self.words - words) * 4;
        (0..count).for_each(|i| self.set(at + 8 * i, 0));
        Some(at)
    }

    /// All of these numbers are 0 again.
    pub fn clear_data(&mut self) {
        let end = self.start as usize + self.words * 4;
        (end - self.data * 4..end).step_by(8).for_each(|at| self.set(at, 0));
    }

    /// Whether a number of [`Zone::data`] is there, and not code.
    pub fn is_data(&self, address: usize) -> bool {
        self.holds(address) && address >= self.start as usize + (self.words - self.data) * 4
    }

    /// Code that was put there jumps from here to there from now on, whatever it did there before.
    pub fn jump(&mut self, from: usize, to: usize) {
        assert!(self.holds(from) && self.holds(to) && !self.is_data(from) && from.is_multiple_of(4) && to.is_multiple_of(4));
        let by = (to as i64 - from as i64) / 4;
        assert!((-(1 << 25)..1 << 25).contains(&by), "too far");
        #[expect(unsafe_code, reason = "see above")]
        // SAFETY: just looked at. A jump may take the place of any instruction while others run it only if that was one, too: here nobody
        // else runs code of this zone.
        unsafe {
            (from as *mut u32).write_volatile(0x1400_0000 | by as u32 & 0x03FF_FFFF);
        }
        ready(from, 4);
    }

    /// A number of eight bytes there.
    pub fn get(&self, address: usize) -> u64 {
        assert!(self.holds(address) && self.holds(address + 7) && address.is_multiple_of(8));
        #[expect(unsafe_code, reason = "see above")]
        // SAFETY: just looked at.
        unsafe {
            (address as *const u64).read_volatile()
        }
    }

    /// Changes a number of eight bytes there.
    pub fn set(&mut self, address: usize, value: u64) {
        assert!(self.holds(address) && self.holds(address + 7) && address.is_multiple_of(8));
        #[expect(unsafe_code, reason = "see above")]
        // SAFETY: just looked at.
        unsafe {
            (address as *mut u64).write_volatile(value);
        }
    }
}

/// What was written there as data is seen as code from now on, by this processor's core and the others.
fn ready(at: usize, bytes: usize) {
    #[cfg(target_arch = "aarch64")]
    #[expect(unsafe_code, reason = "see above")]
    // SAFETY: only cleans caches, of memory that is there.
    unsafe {
        use core::arch::asm;
        const LINE: usize = 64;
        let lines = (at & !(LINE - 1)..at + bytes).step_by(LINE);
        lines.clone().for_each(|line| asm!("dc cvau, {}", in(reg) line, options(nostack, preserves_flags)));
        asm!("dsb ish", options(nostack, preserves_flags));
        lines.for_each(|line| asm!("ic ivau, {}", in(reg) line, options(nostack, preserves_flags)));
        asm!("dsb ish", "isb", options(nostack, preserves_flags));
    }
    #[cfg(not(target_arch = "aarch64"))]
    let _ = (at, bytes);
}
