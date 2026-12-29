//! The firmware's framebuffer, 32 bits per pixel, with several pages in a grid: the firmware allows 2560 lines at most, too
//! few for all pages of 720p below each other.

use crate::mailbox::{self, Error, Message};
use crate::{mmu, println, time};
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
    /// While the mode changes, there are no pages: whoever has one of before draws here.
    nowhere: Option<Vec<u32>>,
    /// Of `flush_part`.
    flushed: usize,
}

impl Framebuffer {
    /// Allocates the framebuffer. That frees the memory of the one before, which must not be used any more.
    pub fn new(width: u32, height: u32) -> Result<Self, Error> {
        // The kernel before may have had HDMI off, and the firmware needs a moment to have it on again: until then it gives nothing, or refuses.
        let begin = time::micros();
        loop {
            let mut m = Self::request(width, height);
            let fb = match mailbox::call(&mut m) {
                Err(Error::Timeout) => return Err(Error::Timeout),
                Err(e) => Err(e),
                Ok(()) => Self::from_answer(&m.0, width, height),
            };
            match fb {
                Err(e) if time::micros() < begin + 500_000 => {
                    println!("no framebuffer yet after {} us: {e:?}, {:x} {:x}", time::micros() - begin, m.0[1], m.0[4]);
                    time::sleep(20_000);
                }
                fb => return fb.inspect(Self::flush),
            }
        }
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
        let mut m = Message([0; 48]);
        m.0[..request.len()].copy_from_slice(&request);
        m.0[0] = request.len() as u32 * 4;
        m
    }

    /// `flush` it before it is used: the cache may still have what was there before.
    pub fn from_answer(m: &[u32; 48], width: u32, height: u32) -> Result<Self, Error> {
        let (got_width, got_height, depth) = (m[5], m[6], m[15]);
        let (address, size, pitch) = ((m[23] & 0x3FFF_FFFF) as usize, m[24] as usize, m[28] as usize);
        let fits = pitch >= width as usize * COLUMNS * 4 && pitch.is_multiple_of(4) && size >= pitch * height as usize * ROWS;
        if (got_width, got_height, depth) != (width, height, 32) || address == 0 || !fits {
            return Err(Error::NoAnswer);
        }
        // SAFETY: the firmware gave us this memory, outside of ours. It is cached, see show_lines.
        let pixels = unsafe { core::slice::from_raw_parts_mut(address as *mut u32, size / 4) };
        Ok(Self { width: width as usize, height: height as usize, pitch, pixels, nowhere: None, flushed: 0 })
    }

    /// Pages of another size from now on, but none that anybody can draw on until `come_back`.
    pub fn go_away(&mut self, width: usize, height: usize) {
        (self.width, self.height, self.flushed) = (width, height, 0);
        self.nowhere = Some(vec![0; width]);
    }

    pub fn come_back(&mut self) {
        assert!(self.width * COLUMNS * 4 <= self.pitch && self.pitch / 4 * self.height * ROWS <= self.pixels.len(), "pages that don't fit");
        self.nowhere = None;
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

    pub fn line(&mut self, page: usize, y: usize) -> &mut [u32] {
        let start = self.start(page, y);
        match &mut self.nowhere {
            Some(nowhere) => nowhere,
            None => &mut self.pixels[start..start + self.width],
        }
    }

    /// Lines drawn by the CPU are in its cache first: this makes them visible to the display.
    pub fn show_lines(&mut self, page: usize, first: usize, count: usize) {
        for y in (first..first + count).filter(|_| self.nowhere.is_none()) {
            mmu::clean(self.address() + self.start(page, y) * 4, self.width * 4);
        }
    }

    pub fn copy_line(&mut self, from: usize, to: usize, y: usize) {
        if self.nowhere.is_some() {
            return;
        }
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
