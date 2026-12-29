//! The graphics chip (V3D 4.2) for effects: runs the jobs of `luneo-beam-gpu`, one at a time, without interrupts.
//!
//! Its MMU stays off, so it sees RAM where the CPU does. Nothing here waits for a picture: `poll` says when it is there.
//! Registers: Linux `drivers/gpu/drm/v3d/v3d_regs.h`; power as in its `bcm2835-power.c`.

use crate::{PERIPHERALS, bench::{Part, note, timed}, mailbox, mmu, println, time};
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, Ordering};
use luneo_beam_gpu::{Effect, Job, Look, Patch, tiles};

/// The jobs' memory, free RAM on every Pi 4.
const GPU_MEMORY: core::ops::Range<usize> = 0x2000_0000..0x2100_0000;

const HUB: usize = 0xFEC0_0000;
const HUB_MMU_CONTROL: usize = HUB + 0x1200;
const HUB_MMU_CACHE_CONTROL: usize = HUB + 0x1000;
const CORE: usize = 0xFEC0_4000;
const IDENT: usize = CORE;
/// "V3D" and the version, 4.
const V3D_4: u32 = 0x0444_3356;
/// Caches of shaders, uniforms and textures; writing drops them.
const SLICE_CACHES: usize = CORE + 0x24;
const L2T_CONTROL: usize = CORE + 0x30;
const L2T_FIRST: usize = CORE + 0x34;
const L2T_LAST: usize = CORE + 0x38;
const L2T_FLUSH: u32 = 1;
const L2T_CLEAN: u32 = 1 | 2 << 1;
const TMU_COMBINER_FLUSH: u32 = 1 << 8;
const INTERRUPT_STATUS: usize = CORE + 0x50;
const INTERRUPT_CLEAR: usize = CORE + 0x58;
const RENDERED: u32 = 1;
const BINNED: u32 = 2;
/// Of the threads for binning and rendering.
const THREAD_STATUS: [usize; 2] = [CORE + 0x100, CORE + 0x104];
const THREAD_RUNS: u32 = 1 << 5;
const TILE_STATE: usize = CORE + 0x15C;
const TILE_STATE_ON: u32 = 2;
const BIN_FIRST: usize = CORE + 0x160;
const RENDER_FIRST: usize = CORE + 0x164;
const BIN_LAST: usize = CORE + 0x168;
const RENDER_LAST: usize = CORE + 0x16C;
const TILE_LISTS: usize = CORE + 0x170;
const TILE_LISTS_SIZE: usize = CORE + 0x174;
const MORE_TILE_LISTS_SIZE: usize = CORE + 0x30C;
const ERROR: usize = CORE + 0xF20;

const POWER_GRAFX: usize = PERIPHERALS + 0x10_010C;
const OUT_OF_RESET: u32 = 1 << 6;
const PASSWORD: u32 = 0x5A00_0000;
/// The bridge between the chip and the bus.
const BRIDGE: usize = 0xFEC1_1000;
const BRIDGE_IDENT: usize = BRIDGE + 0x20;
const BRDG: u32 = 0x6272_6467;
const BRIDGE_SLAVE: usize = BRIDGE + 8;
const BRIDGE_MASTER: usize = BRIDGE + 0xC;

const CLOCK: u32 = 5;
const SET_CLOCK_STATE: u32 = 0x0003_8001;

/// A picture takes about 10 ms.
const PATIENCE_US: u64 = 200_000;

/// Whether its registers answer.
static POWERED: AtomicBool = AtomicBool::new(false);

fn read(address: usize) -> u32 {
    // SAFETY: only called with registers of the chip and its power.
    unsafe { read_volatile(address as *const u32) }
}

fn write(address: usize, value: u32) {
    // SAFETY: as in read. What was written to RAM before is there first.
    unsafe {
        core::arch::asm!("dsb sy", options(nostack));
        write_volatile(address as *mut u32, value);
    }
}

fn wait(mut done: impl FnMut() -> bool) -> bool {
    let end = time::micros() + 10_000;
    while !done() {
        if time::micros() > end {
            return false;
        }
    }
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Idle,
    Binning,
    Rendering,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Busy,
    /// Nothing to do: the last picture is there.
    Done,
    /// The chip doesn't work, now or ever.
    Failed,
}

pub struct Gpu {
    /// Not tried yet: `None`.
    works: Option<bool>,
    /// In its memory: for which effect and screen.
    loaded: Option<(Effect, (usize, usize), Job)>,
    step: Step,
    started: u64,
    /// Address and length of the picture being drawn.
    target: (usize, usize),
    /// Of the last picture.
    took: u64,
}

impl Gpu {
    pub fn new() -> Self {
        Self { works: None, loaded: None, step: Step::Idle, started: 0, target: (0, 0), took: 0 }
    }

    /// Microseconds the last picture took.
    #[cfg(feature = "test-keys")]
    pub fn took(&self) -> u64 {
        self.took
    }

    /// Begins to draw a picture of `picture` pixels to a page for a screen of `screen` pixels; `line` gives its lines. False: not with
    /// this effect, on this screen or with this chip. Only when it isn't busy.
    pub fn start(&mut self, look: Look, picture: (usize, usize), screen: (usize, usize), page: (usize, usize), line: impl FnMut(usize, &mut [u32])) -> bool {
        assert!(self.step == Step::Idle);
        let Some(job) = Job::new(look.effect, screen) else { return false };
        if !*self.works.get_or_insert_with(power) {
            return false;
        }
        if self.loaded.is_none_or(|(e, s, _)| (e, s) != (look.effect, screen)) {
            load(&job);
            self.loaded = Some((look.effect, screen, job));
        }
        timed(Part::Upload, || upload(&job, picture, line));
        let (address, pitch) = page;
        job.target(address, pitch).into_iter().chain(job.controls(look.values(picture, screen))).for_each(patch);
        self.target = (address, pitch * screen.1);
        // Nothing may go from the cache over the new picture.
        timed(Part::CleanBefore, || mmu::clean_invalidate(address, pitch * screen.1));

        let ([first, last, ..], [lists, size, state]) = (job.commands(), job.tiles());
        write(INTERRUPT_CLEAR, !0);
        write(MORE_TILE_LISTS_SIZE, 0);
        forget_caches();
        write(TILE_LISTS, lists);
        write(TILE_LISTS_SIZE, size);
        write(TILE_STATE, state | TILE_STATE_ON);
        write(BIN_FIRST, first);
        write(BIN_LAST, last);
        (self.step, self.started) = (Step::Binning, time::micros());
        true
    }

    /// Call often until it isn't busy any more.
    pub fn poll(&mut self) -> Progress {
        let status = if self.step == Step::Idle { 0 } else { read(INTERRUPT_STATUS) };
        match (self.step, &self.loaded) {
            (Step::Binning, Some((.., job))) if status & BINNED != 0 => {
                let [.., first, last] = job.commands();
                forget_caches();
                write(RENDER_FIRST, first);
                write(RENDER_LAST, last);
                self.step = Step::Rendering;
                note(Part::Binned, time::micros() - self.started);
            }
            (Step::Rendering, _) if status & RENDERED != 0 => {
                self.step = Step::Idle;
                self.took = time::micros() - self.started;
                note(Part::Rendered, self.took);
                if !clean_caches() {
                    return self.fail();
                }
                // What the CPU read ahead meanwhile is old.
                timed(Part::CleanAfter, || mmu::clean_invalidate(self.target.0, self.target.1));
            }
            (Step::Idle, _) => {}
            _ if time::micros() > self.started + PATIENCE_US => return self.fail(),
            _ => {}
        }
        match self.step {
            _ if self.works == Some(false) => Progress::Failed,
            Step::Idle => Progress::Done,
            _ => Progress::Busy,
        }
    }

    fn fail(&mut self) -> Progress {
        println!("graphics chip: no picture, interrupts {:#x}, threads {:x?}, error {:#x}", read(INTERRUPT_STATUS), THREAD_STATUS.map(read), read(ERROR));
        (self.works, self.step) = (Some(false), Step::Idle);
        Progress::Failed
    }
}

/// Before another kernel starts: the chip must not write into it.
pub fn stop() {
    if POWERED.load(Ordering::Relaxed) && !wait(|| THREAD_STATUS.iter().all(|&s| read(s) & THREAD_RUNS == 0)) {
        write(POWER_GRAFX, PASSWORD | read(POWER_GRAFX) & 0xFF_FFFF & !OUT_OF_RESET);
    }
}

fn power() -> bool {
    let start = time::micros();
    let rate = || mailbox::property(mailbox::CLOCK_RATE, [CLOCK, 0]).map_or(0, |[_, hz]| hz);
    let clock = |on: u32| mailbox::property(SET_CLOCK_STATE, [CLOCK, on]).is_ok();
    let max = mailbox::property(mailbox::MAX_CLOCK_RATE, [CLOCK, 0]).map_or(0, |[_, hz]| hz);
    // The clock has to be there while the bridge opens, but not while the reset ends.
    let _ = clock(1) && mailbox::property(mailbox::SET_CLOCK_RATE, [CLOCK, max, 0]).is_ok();
    time::sleep(1000);
    clock(0);
    write(POWER_GRAFX, PASSWORD | read(POWER_GRAFX) & 0xFF_FFFF | OUT_OF_RESET);
    if !clock(1) || read(BRIDGE_IDENT) != BRDG {
        println!("graphics chip: no clock or no bridge");
        return false;
    }
    for side in [BRIDGE_MASTER, BRIDGE_SLAVE] {
        write(side, PASSWORD | read(side) & 0xFF_FFFF & !1);
        if !wait(|| read(side) & 2 == 0) {
            println!("graphics chip: the bridge stays closed");
            return false;
        }
    }
    let ident = read(IDENT);
    if ident != V3D_4 {
        println!("graphics chip: unknown, {ident:#x}");
        return false;
    }
    POWERED.store(true, Ordering::Relaxed);
    write(HUB_MMU_CONTROL, 0);
    write(HUB_MMU_CACHE_CONTROL, 0);
    // All of the memory when a cache is cleaned or dropped.
    write(L2T_FIRST, 0);
    write(L2T_LAST, !0);
    println!("graphics chip: on after {} us, {} MHz", time::micros() - start, rate() / 1_000_000);
    true
}

fn forget_caches() {
    write(L2T_CONTROL, L2T_FLUSH);
    write(SLICE_CACHES, 0x0F0F_0F0F);
}

/// What the chip has drawn goes to RAM.
fn clean_caches() -> bool {
    wait(|| read(L2T_CONTROL) & L2T_FLUSH == 0) && {
        write(L2T_CONTROL, TMU_COMBINER_FLUSH);
        wait(|| read(L2T_CONTROL) & TMU_COMBINER_FLUSH == 0)
    } && {
        write(L2T_CONTROL, L2T_CLEAN);
        wait(|| read(L2T_CONTROL) & L2T_FLUSH == 0)
    }
}

/// Of the chip's memory, while it doesn't run.
fn memory(address: usize, len: usize) -> &'static mut [u8] {
    assert!(address >= GPU_MEMORY.start && address + len <= GPU_MEMORY.end);
    // SAFETY: nothing else uses this memory, and the callers let go of it before the next call.
    unsafe { core::slice::from_raw_parts_mut(address as *mut u8, len) }
}

fn load(job: &Job) {
    for (address, size, content) in job.buffers() {
        let to = memory(address, size);
        to[..content.len()].copy_from_slice(content);
        to[content.len()..].fill(0);
        mmu::clean(address, size);
    }
    memory(job.texture(), tiles::LEN * 4).fill(0);
}

fn patch(p: Patch) {
    memory(p.address, 4).copy_from_slice(&p.bytes);
    mmu::clean(p.address, 4);
}

/// The picture into the texture, with its black border.
fn upload(job: &Job, (width, height): (usize, usize), mut line: impl FnMut(usize, &mut [u32])) {
    use tiles::{BORDER, HEIGHT, LEN, WIDTH, index};
    assert!(width + 2 * BORDER <= WIDTH && height + 2 * BORDER <= HEIGHT);
    let texture = memory(job.texture(), LEN * 4);
    let mut buffer = [0; WIDTH];
    let used = BORDER..BORDER + height;
    for y in 0..height + 2 * BORDER {
        buffer.fill(0);
        if used.contains(&y) {
            line(y - BORDER, &mut buffer[BORDER..BORDER + width]);
        }
        for (x, p) in buffer[..width + 2 * BORDER].iter().enumerate() {
            // Red is the first byte there, blue in the framebuffer.
            let at = index(x, y) * 4;
            texture[at..at + 4].copy_from_slice(&(p.swap_bytes() >> 8 | 0xFF00_0000).to_le_bytes());
        }
    }
    // Columns lie behind each other: only those with a part of the picture.
    timed(Part::CleanTexture, || mmu::clean(job.texture(), index((width + 2 * BORDER).next_multiple_of(32) - 1, HEIGHT - 1) * 4 + 4));
}
