//! The graphics chip (V3D 4.2): runs the jobs of `luneo-beam-gpu` for effects and those of `luneo-beam-scene`, one at a time, without interrupts.
//!
//! Its MMU stays off, so it sees RAM where the CPU does. Nothing here waits for a picture: `poll` says when it is there.
//! Registers: Linux `drivers/gpu/drm/v3d/v3d_regs.h`; power as in its `bcm2835-power.c`.

use crate::{PERIPHERALS, mailbox, mmu, println, time};
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, Ordering};
use luneo_beam_gpu::{Effect, Job, Look, Patch, tiles};

/// The jobs' memory, free RAM on every Pi 4. Whoever has the `Gpu` may use it while it isn't busy.
pub const GPU_MEMORY: core::ops::Range<usize> = 0x2000_0000..0x2100_0000;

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
/// The lists of the tiles need more memory: binning waits until it gets some.
const WANTS_MORE: u32 = 4;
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
const MORE_TILE_LISTS: usize = CORE + 0x308;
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
/// After so many failures without a picture in between the chip stays off: each one costs our patience.
const TRIES: u32 = 3;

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

/// What the chip needs to know for a picture.
#[derive(Clone, Copy, Debug)]
pub struct Work {
    /// First and behind the last command.
    pub bin: [u32; 2],
    pub render: [u32; 2],
    /// Address and size of the memory for the lists of tiles, and of what they can have if that isn't enough.
    pub lists: [u32; 2],
    pub more: [u32; 2],
    /// Address of the tiles' state.
    pub state: u32,
    /// Address and length of the picture.
    pub target: (usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Busy,
    /// Nothing to do: the last picture is there.
    Done,
    /// There is no last picture. Said until the next one begins, which may work again.
    Failed,
}

pub struct Gpu {
    /// `None`: not tried yet, or off since a job failed.
    works: Option<bool>,
    /// The last job did, and how many did one after the other.
    failed: bool,
    failures: u32,
    /// In its memory: for which effect and screen.
    loaded: Option<(Effect, (usize, usize), Job)>,
    step: Step,
    started: u64,
    work: Option<Work>,
    /// Memory for lists that hasn't been given away yet.
    more: [u32; 2],
    /// Of the last picture: all of it, and only the binning.
    took: u64,
    binned: u64,
}

/// So much at a time for lists that ask for more.
const PIECE: u32 = 256 << 10;

impl Gpu {
    pub fn new() -> Self {
        Self { works: None, failed: false, failures: 0, loaded: None, step: Step::Idle, started: 0, work: None, more: [0; 2], took: 0, binned: 0 }
    }

    /// Microseconds the last picture took.
    #[cfg(feature = "test-keys")]
    pub fn took(&self) -> u64 {
        self.took
    }

    /// Of these, how many the binning took, and how many bytes the lists of tiles had to ask for.
    #[cfg(feature = "test-keys")]
    pub fn binned(&self) -> (u64, u32) {
        (self.binned, self.work.map_or(0, |w| w.more[1] - self.more[1]))
    }

    /// Whether the chip is there; switches it on. The effect that was in its memory has to be loaded again: somebody else wants it.
    #[cfg(feature = "test-keys")]
    pub fn take(&mut self) -> bool {
        self.loaded = None;
        self.step == Step::Idle && *self.works.get_or_insert_with(power)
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
        upload(&job, picture, line);
        let (address, pitch) = page;
        job.target(address, pitch).into_iter().chain(job.controls(look.values(picture, screen))).for_each(patch);
        let ([first, last, render, end], [lists, size, state]) = (job.commands(), job.tiles());
        self.begin(Work { bin: [first, last], render: [render, end], lists: [lists, size], more: [0; 2], state, target: (address, pitch * screen.1) });
        true
    }

    /// Lets the chip draw. All it reads has left the CPU's cache already. Only when it isn't busy.
    pub fn begin(&mut self, work: Work) {
        assert!(self.step == Step::Idle && self.works == Some(true));
        self.failed = false;
        // Nothing may go from the cache over the new picture.
        mmu::clean_invalidate(work.target.0, work.target.1);
        write(INTERRUPT_CLEAR, !0);
        write(MORE_TILE_LISTS_SIZE, 0);
        forget_caches();
        write(TILE_LISTS, work.lists[0]);
        write(TILE_LISTS_SIZE, work.lists[1]);
        write(TILE_STATE, work.state | TILE_STATE_ON);
        write(BIN_FIRST, work.bin[0]);
        write(BIN_LAST, work.bin[1]);
        (self.step, self.started, self.more, self.work) = (Step::Binning, time::micros(), work.more, Some(work));
    }

    /// Call often until it isn't busy any more.
    pub fn poll(&mut self) -> Progress {
        let status = if self.step == Step::Idle { 0 } else { read(INTERRUPT_STATUS) };
        match (self.step, &self.work) {
            (Step::Binning, Some(work)) if status & BINNED != 0 => {
                forget_caches();
                write(RENDER_FIRST, work.render[0]);
                write(RENDER_LAST, work.render[1]);
                (self.step, self.binned) = (Step::Rendering, time::micros() - self.started);
            }
            // Said once each time, as in `v3d_irq.c`. With nothing left it waits until our patience ends.
            (Step::Binning, _) if status & WANTS_MORE != 0 && self.more[1] > 0 => {
                let size = self.more[1].min(PIECE);
                write(INTERRUPT_CLEAR, WANTS_MORE);
                write(MORE_TILE_LISTS, self.more[0]);
                write(MORE_TILE_LISTS_SIZE, size);
                self.more = [self.more[0] + size, self.more[1] - size];
            }
            (Step::Rendering, Some(work)) if status & RENDERED != 0 => {
                self.step = Step::Idle;
                self.took = time::micros() - self.started;
                let target = work.target;
                if !clean_caches() {
                    return self.fail();
                }
                self.failures = 0;
                // What the CPU read ahead meanwhile is old.
                mmu::clean_invalidate(target.0, target.1);
            }
            (Step::Idle, _) => {}
            _ if time::micros() > self.started + PATIENCE_US => return self.fail(),
            _ => {}
        }
        match self.step {
            _ if self.failed || self.works == Some(false) => Progress::Failed,
            Step::Idle => Progress::Done,
            _ => Progress::Busy,
        }
    }

    fn fail(&mut self) -> Progress {
        println!("graphics chip: no picture, interrupts {:#x}, threads {:x?}, error {:#x}", read(INTERRUPT_STATUS), THREAD_STATUS.map(read), read(ERROR));
        // Off, so that it forgets the job; whoever wants the next picture switches it on again.
        off();
        self.failures += 1;
        self.works = (self.failures >= TRIES).then_some(false);
        (self.failed, self.loaded, self.step) = (true, None, Step::Idle);
        Progress::Failed
    }
}

/// Before another kernel starts: the chip must not write into it.
pub fn stop() {
    if POWERED.load(Ordering::Relaxed) && !wait(|| THREAD_STATUS.iter().all(|&s| read(s) & THREAD_RUNS == 0)) {
        write(POWER_GRAFX, PASSWORD | read(POWER_GRAFX) & 0xFF_FFFF & !OUT_OF_RESET);
    }
}

/// As `bcm2835_asb_power_off`: first the bridge, then the reset. A chip that hangs may never say that its side is closed.
fn off() {
    POWERED.store(false, Ordering::Relaxed);
    let closed = [BRIDGE_SLAVE, BRIDGE_MASTER].map(|side| {
        write(side, PASSWORD | read(side) & 0xFF_FFFF | 1);
        wait(|| read(side) & 2 != 0)
    });
    write(POWER_GRAFX, PASSWORD | read(POWER_GRAFX) & 0xFF_FFFF & !OUT_OF_RESET);
    println!("graphics chip: reset, bridge closed {closed:?}");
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
pub fn memory(address: usize, len: usize) -> &'static mut [u8] {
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
    mmu::clean(job.texture(), index((width + 2 * BORDER).next_multiple_of(32) - 1, HEIGHT - 1) * 4 + 4);
}
