//! The firmware's framebuffer, 32 bits per pixel, with several pages in a grid: the firmware allows 2560 lines at most, too
//! few for all pages of 720p below each other.

use crate::bench::{Part, timed};
use crate::mailbox::{self, Error, Message};
use crate::mmu;
use alloc::{vec, vec::Vec};

const SET_PHYSICAL_SIZE: u32 = 0x0004_8003;
const SET_VIRTUAL_SIZE: u32 = 0x0004_8004;
const SET_DEPTH: u32 = 0x0004_8005;
const SET_PIXEL_ORDER: u32 = 0x0004_8006;
const ALLOCATE: u32 = 0x0004_0001;
const GET_PITCH: u32 = 0x0004_0008;
/// First byte of a pixel is blue: 0x00RRGGBB as a little endian word.
const BGR: u32 = 0;

const SET_VIRTUAL_OFFSET: u32 = 0x0004_8009;
/// On the screen, waiting for the vsync, replaced while waiting, being drawn.
pub const PAGES: usize = COLUMNS * ROWS;
pub const COLUMNS: usize = 2;
const ROWS: usize = 2;

pub struct Framebuffer {
    pub width: usize,
    pub height: usize,
    /// Bytes from line to line.
    pub pitch: usize,
    pixels: &'static mut [u32],
    caches: [Cache; PAGES],
    /// While the mode changes, there are no pages: whoever has one of before draws here.
    nowhere: Option<Vec<u32>>,
    /// Of `flush_part`.
    flushed: usize,
}

/// What the CPU's caches may have of a page.
#[derive(Clone, Copy)]
struct Cache {
    /// Pixels that aren't in RAM yet.
    new: bool,
    /// Pixels from before the graphics chip drew.
    old: bool,
}

impl Framebuffer {
    /// Allocates the framebuffer. That frees the memory of the one before, which must not be used any more.
    pub fn new(width: u32, height: u32) -> Result<Self, Error> {
        let mut m = Self::request(width, height);
        mailbox::call(&mut m)?;
        Self::from_answer(&m.0, width, height).inspect(Self::flush)
    }

    /// Asks for one. `from_answer` makes it of the answer.
    pub fn request(width: u32, height: u32) -> Message {
        // One message, so the firmware sets everything up together.
        let request = [
            0, 0,
            SET_PHYSICAL_SIZE, 8, 0, width, height,
            SET_VIRTUAL_SIZE, 8, 0, width * COLUMNS as u32, height * ROWS as u32,
            SET_DEPTH, 4, 0, 32,
            SET_PIXEL_ORDER, 4, 0, BGR,
            ALLOCATE, 8, 0, 4096, 0,
            GET_PITCH, 4, 0, 0,
            0,
        ];
        let mut m = Message([0; mailbox::WORDS]);
        m.0[..request.len()].copy_from_slice(&request);
        m.0[0] = request.len() as u32 * 4;
        m
    }

    /// `flush` it before it is used: the cache may still have what was there before.
    pub fn from_answer(m: &[u32; mailbox::WORDS], width: u32, height: u32) -> Result<Self, Error> {
        let (got_width, got_height, depth) = (m[5], m[6], m[15]);
        let (address, size, pitch) = ((m[23] & 0x3FFF_FFFF) as usize, m[24] as usize, m[28] as usize);
        let fits = pitch >= width as usize * COLUMNS * 4 && pitch.is_multiple_of(4) && size >= pitch * height as usize * ROWS;
        if (got_width, got_height, depth) != (width, height, 32) || address == 0 || !fits {
            return Err(Error::NoAnswer);
        }
        // SAFETY: the firmware gave us this memory, outside of ours. It is cached, see show_lines.
        let pixels = unsafe { core::slice::from_raw_parts_mut(address as *mut u32, size / 4) };
        Ok(Self { width: width as usize, height: height as usize, pitch, pixels, caches: [Cache { new: true, old: true }; PAGES], nowhere: None, flushed: 0 })
    }

    /// Pages of another size from now on, but none that anybody can draw on until `come_back`.
    pub fn go_away(&mut self, width: usize, height: usize) {
        (self.width, self.height, self.flushed) = (width, height, 0);
        self.nowhere = Some(vec![0; width]);
    }

    pub fn come_back(&mut self) {
        assert!(self.width * COLUMNS * 4 <= self.pitch && self.pitch / 4 * self.height * ROWS <= self.pixels.len(), "pages that don't fit");
        self.nowhere = None;
        // Each page now has parts of others.
        self.caches = [Cache { new: true, old: true }; PAGES];
    }

    /// Also while it is away.
    pub fn clear_line(&mut self, page: usize, y: usize) {
        let start = self.start(page, y);
        self.pixels[start..start + self.width].fill(0);
        mmu::clean(self.address() + start * 4, self.width * 4);
    }

    pub fn address(&self) -> usize {
        self.pixels.as_ptr() as usize
    }

    pub fn page_address(&self, page: usize) -> usize {
        self.address() + self.start(page, 0) * 4
    }

    /// Index of the first pixel of a line.
    fn start(&self, page: usize, y: usize) -> usize {
        (page / COLUMNS * self.height + y) * self.pitch / 4 + page % COLUMNS * self.width
    }

    /// The graphics chip is about to draw the whole page.
    pub fn give_to_chip(&mut self, page: usize) {
        if self.caches[page].new {
            self.forget(page);
        }
        self.caches[page] = Cache { new: false, old: true };
    }

    /// Before the CPU looks at a page.
    fn take(&mut self, page: usize, changes: bool) {
        if self.nowhere.is_some() {
            return;
        }
        if self.caches[page].old {
            timed(Part::CleanAfter, || self.forget(page));
            self.caches[page].old = false;
        }
        self.caches[page].new |= changes;
    }

    /// Nothing of the page is in the caches any more.
    fn forget(&self, page: usize) {
        for y in 0..self.height {
            mmu::clean_invalidate(self.address() + self.start(page, y) * 4, self.width * 4);
        }
    }

    /// To read only: a page from the graphics chip needs no cleaning then, before the chip gets it again.
    pub fn seen(&mut self, page: usize, y: usize) -> &[u32] {
        self.take(page, false);
        let start = self.start(page, y);
        match &self.nowhere {
            Some(nowhere) => nowhere,
            None => &self.pixels[start..start + self.width],
        }
    }

    /// How many pixels in the middle of a page the CPU sees otherwise than they are in RAM. `careless`: without forgetting first what it had
    /// read before. Few lines, so that the caches still have them at the next look.
    #[cfg(feature = "bench")]
    pub fn wrong(&mut self, page: usize, careless: bool) -> usize {
        let lines = self.height / 2..self.height / 2 + 16;
        self.caches[page].old &= !careless;
        let seen: Vec<u32> = lines.clone().flat_map(|y| self.seen(page, y).to_vec()).collect();
        self.forget(page);
        let width = self.width;
        lines.enumerate().map(|(i, y)| self.seen(page, y).iter().zip(&seen[i * width..]).filter(|(a, b)| a != b).count()).sum()
    }

    pub fn line(&mut self, page: usize, y: usize) -> &mut [u32] {
        self.take(page, true);
        let start = self.start(page, y);
        match &mut self.nowhere {
            Some(nowhere) => nowhere,
            None => &mut self.pixels[start..start + self.width],
        }
    }

    /// Whether the left half of this page has more than one colour, as far as 16 points between top and bottom tell. The SCART output rounds the lower bits.
    #[cfg(feature = "test-keys")]
    pub fn is_mixed(&mut self, page: usize) -> bool {
        let (x, height) = (self.width / 4, self.height);
        let mut colours = (4..20).map(|n| height * n / 24).map(|y| self.seen(page, y)[x] & 0xC0_C0C0);
        let first = colours.next();
        colours.any(|c| Some(c) != first)
    }

    /// Lines drawn by the CPU are in its cache first: this makes them visible to the display.
    pub fn show_lines(&mut self, page: usize, first: usize, count: usize) {
        for y in (first..first + count).filter(|_| self.nowhere.is_none()) {
            mmu::clean(self.address() + self.start(page, y) * 4, self.width * 4);
        }
    }

    /// Line `y` is to be as the one before.
    pub fn repeat_line(&mut self, page: usize, y: usize) {
        if self.nowhere.is_some() {
            return;
        }
        self.take(page, true);
        let (from, to) = (self.start(page, y - 1), self.start(page, y));
        self.pixels.copy_within(from..from + self.width, to);
    }

    pub fn copy_line(&mut self, from: usize, to: usize, y: usize) {
        if self.nowhere.is_some() {
            return;
        }
        self.take(from, false);
        self.take(to, true);
        let (from, to) = (self.start(from, y), self.start(to, y));
        self.pixels.copy_within(from..from + self.width, to);
    }

    /// Before the memory goes back to the firmware: nothing may be written to it from the cache later.
    pub fn flush(&self) {
        mmu::clean_invalidate(self.address(), self.pixels.len() * 4);
    }

    /// The same in pieces. True: that was the last one.
    pub fn flush_part(&mut self) -> bool {
        const PIECE: usize = 256 << 10;
        let size = self.pixels.len() * 4;
        let len = PIECE.min(size - self.flushed);
        mmu::clean_invalidate(self.address() + self.flushed, len);
        self.flushed += len;
        self.flushed == size
    }

    /// Lets the firmware show a page.
    pub fn pan(&mut self, page: usize) {
        let _ = mailbox::property(SET_VIRTUAL_OFFSET, [(page % COLUMNS * self.width) as u32, (page / COLUMNS * self.height) as u32]);
    }
}
