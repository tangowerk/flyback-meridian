//! The graphics chip (V3D 4.2): runs the jobs of `luneo-beam-gpu` for effects and those of `luneo-beam-scene`, one at a time, without interrupts.
//!
//! Its MMU is off, so it sees RAM where the CPU does, unless an app has it (chip.rs). Nothing here waits for a picture: `poll` says when it is there.
//! Registers: Linux `drivers/gpu/drm/v3d/v3d_regs.h`; power as in its `bcm2835-power.c`.

use crate::{PERIPHERALS, bench::{Part, note, timed}, chip, chip_map::{self, Map}, cores, heap, mailbox, mmu, println, time};
use alloc::{format, string::String};
use core::ops::Range;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, Ordering};
use core::task::Poll;
use luneo_beam_gpu::{Effect, Job, Look, Patch, tiles};

/// The jobs' memory, free RAM on every Pi 4. Whoever has the `Gpu` may use it while it isn't busy.
pub const GPU_MEMORY: Range<usize> = 0x2000_0000..0x2100_0000;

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

/// One job on its way through the chip, for whoever has it: core 0, or core 1 for an app (chip.rs). It doesn't print.
pub struct Run {
    work: Work,
    /// The binning is done, after so many microseconds.
    binned: Option<u64>,
    started: u64,
    /// Memory for lists that hasn't been given away yet.
    more: [u32; 2],
}

impl Run {
    /// Not while another one is on its way.
    pub fn begin(work: Work) -> Self {
        write(INTERRUPT_CLEAR, !0);
        write(MORE_TILE_LISTS_SIZE, 0);
        forget_caches();
        write(TILE_LISTS, work.lists[0]);
        write(TILE_LISTS_SIZE, work.lists[1]);
        write(TILE_STATE, work.state | TILE_STATE_ON);
        write(BIN_FIRST, work.bin[0]);
        write(BIN_LAST, work.bin[1]);
        Self { work, binned: None, started: time::micros(), more: work.more }
    }

    /// Call often. How many microseconds all of it took, once it is done. An error: it won't be any more, and the chip needs a reset.
    pub fn poll(&mut self) -> Poll<Result<u64, ()>> {
        let status = read(INTERRUPT_STATUS);
        if self.binned.is_some() {
            if status & RENDERED != 0 {
                let took = time::micros() - self.started;
                return Poll::Ready(if clean_caches() { Ok(took) } else { Err(()) });
            }
        } else if status & BINNED != 0 {
            forget_caches();
            write(RENDER_FIRST, self.work.render[0]);
            write(RENDER_LAST, self.work.render[1]);
            self.binned = Some(time::micros() - self.started);
        } else if status & WANTS_MORE != 0 && self.more[1] > 0 {
            // Said once each time, as in `v3d_irq.c`. With nothing left it waits until our patience ends.
            let size = self.more[1].min(PIECE);
            write(INTERRUPT_CLEAR, WANTS_MORE);
            write(MORE_TILE_LISTS, self.more[0]);
            write(MORE_TILE_LISTS_SIZE, size);
            self.more = [self.more[0].wrapping_add(size), self.more[1] - size];
        }
        if time::micros() > self.started + PATIENCE_US { Poll::Ready(Err(())) } else { Poll::Pending }
    }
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
    /// Size of the picture in the texture.
    holds: (usize, usize),
    run: Option<Run>,
    /// Of the last picture: all of it, only the binning, and how much memory its lists had to ask for.
    took: u64,
    binned: (u64, u32),
    /// What an app sees of the RAM that has the chip now, and its room.
    lent: Option<(usize, Map)>,
}

/// So much at a time for lists that ask for more.
const PIECE: u32 = 256 << 10;

impl Gpu {
    pub fn new() -> Self {
        Self { works: None, failed: false, failures: 0, loaded: None, run: None, took: 0, holds: (0, 0), binned: (0, 0), lent: None }
    }

    /// Microseconds the last picture took.
    #[cfg(any(feature = "test-keys", feature = "film"))]
    pub fn took(&self) -> u64 {
        self.took
    }

    /// Of these, how many the binning took, and how many bytes the lists of tiles had to ask for.
    #[cfg(feature = "film-test")]
    pub fn binned(&self) -> (u64, u32) {
        self.binned
    }

    /// Whether the chip is there; switches it on. The effect that was in its memory has to be loaded again: somebody else wants it.
    #[cfg(feature = "film")]
    pub fn take(&mut self) -> bool {
        self.loaded = None;
        self.run.is_none() && self.take_back() && *self.works.get_or_insert_with(power)
    }

    /// Begins to draw a picture of `picture` pixels to a page for a screen of `screen` pixels. False: not with this effect, on this screen or
    /// with this chip. Only when it isn't busy. Of the page nothing changed may be in the CPU's cache, it would go over the new picture later;
    /// and what the CPU has read of it is old when it is done.
    pub fn start(&mut self, look: Look, picture: (usize, usize), screen: (usize, usize), page: (usize, usize), pixels: &[u32]) -> bool {
        assert!(self.run.is_none());
        let Some(job) = Job::new(look.effect, screen) else { return false };
        if !self.take_back() || !*self.works.get_or_insert_with(power) {
            return false;
        }
        if self.loaded.is_none_or(|(e, s, _)| (e, s) != (look.effect, screen)) {
            load(&job);
            (self.loaded, self.holds) = (Some((look.effect, screen, job)), (0, 0));
        }
        if self.holds != picture {
            // Black where the one before was larger.
            memory(job.texture(), tiles::LEN).fill(0u32);
            mmu::clean(job.texture(), tiles::LEN * 4);
            self.holds = picture;
        }
        timed(Part::Upload, || tiles::put(memory(job.texture(), tiles::LEN), picture, pixels));
        timed(Part::CleanTexture, || tiles::used(picture).for_each(|part| mmu::clean(job.texture() + part.start * 4, part.len() * 4)));
        let (address, pitch) = page;
        job.target(address, pitch).into_iter().chain(job.controls(look.values(picture, screen))).for_each(patch);
        let ([first, last, render, end], [lists, size, state]) = (job.commands(), job.tiles());
        self.begin(Work { bin: [first, last], render: [render, end], lists: [lists, size], more: [0; 2], state });
        true
    }

    /// Lets the chip draw. All it reads has left the CPU's cache already; for where it draws the same counts as in `start`. Only when it isn't busy.
    pub fn begin(&mut self, work: Work) {
        assert!(self.run.is_none() && self.works == Some(true) && self.lent.is_none());
        self.failed = false;
        self.run = Some(Run::begin(work));
    }

    /// Call often until it isn't busy any more.
    pub fn poll(&mut self) -> Progress {
        if let Some(run) = &mut self.run {
            let before = run.binned;
            let done = run.poll();
            if let (None, Some(us)) = (before, run.binned) {
                note(Part::Binned, us);
            }
            self.binned = (run.binned.unwrap_or(0), run.work.more[1] - run.more[1]);
            match done {
                Poll::Pending => return Progress::Busy,
                Poll::Ready(Ok(us)) => {
                    note(Part::Rendered, us);
                    (self.took, self.run, self.failures) = (us, None, 0);
                }
                Poll::Ready(Err(())) => self.fail(),
            }
        }
        if self.failed || self.works == Some(false) { Progress::Failed } else { Progress::Done }
    }

    fn fail(&mut self) {
        println!("graphics chip: no picture, {}", state());
        // Off, so that it forgets the job; whoever wants the next picture switches it on again.
        off();
        self.failures += 1;
        self.works = (self.failures >= TRIES).then_some(false);
        (self.failed, self.loaded, self.run) = (true, None, None);
    }

    /// An app has the chip from here on, and the chip sees nothing but `open` of its room, for which core 1 must be free. False: it doesn't work, or
    /// it is busy. The effects are off meanwhile.
    pub fn lend(&mut self, room: usize, open: Range<usize>) -> bool {
        if self.lent.as_ref().is_some_and(|l| l.0 == room) {
            return true;
        }
        if self.poll() == Progress::Busy || !self.take_back() {
            return false;
        }
        let begin = time::micros();
        // Registers of programs keep what was in them, too: it begins anew after whoever had it before.
        if self.works.take().is_some() {
            off();
        }
        self.loaded = None;
        if !*self.works.get_or_insert_with(power) {
            return false;
        }
        let map = self.lent.insert((room, Map::new()));
        // As the lowest 32 bits of the addresses that the app itself has.
        map.1.open(open.start, heap::start(room) + open.start..heap::start(room) + open.end, true);
        if !empty_tiles() || !map.1.enter() {
            (self.lent, self.works) = (None, Some(false));
            return false;
        }
        chip::give_to(Some(room));
        println!("graphics chip: for the app from here on, after {} us", time::micros() - begin);
        true
    }

    /// The kernel has it again. False: not while an app may be at work with it, or was a moment ago.
    pub fn take_back(&mut self) -> bool {
        if self.lent.is_none() {
            return true;
        }
        let free = !cores::busy() && !cores::has_failed() && time::micros() >= chip::last_used() + LENT_US;
        if free {
            self.end_loan();
        }
        free
    }

    fn end_loan(&mut self) {
        chip::give_to(None);
        chip_map::leave();
        self.lent = None;
    }

    /// Another app moves into this room. Core 1 must be free.
    pub fn leaves(&mut self, room: usize) {
        if self.lent.as_ref().is_some_and(|l| l.0 == room) {
            self.end_loan();
        }
    }

    /// After a guest was stopped or has crashed, and before its room gets another one: what it had begun ends here.
    pub fn after_crash(&mut self) {
        if chip::was_at_work() {
            println!("graphics chip: {}", state());
            off();
            (self.lent, self.loaded, self.works) = (None, None, None);
            chip::give_to(None);
        }
    }
}

/// A list for the chip that goes through tiles, at the beginning of its memory: `clear` fills each with this colour, `store` (address, bytes of a line of 512 pixels) writes what
/// is in it to RAM, as if it had been drawn. First and behind the last command. Packets as in Mesa's `v3d_packet.xml`.
pub fn tiles(clear: Option<u32>, store: Option<(u32, u32)>) -> [u32; 2] {
    const TILES: u32 = 8;
    let (mut list, mut at) = ([0u8; 512], 0);
    let mut packet = |code: u8, value: u128, len: usize| {
        list[at] = code;
        list[at + 1..at + 1 + len].copy_from_slice(&value.to_le_bytes()[..len]);
        at += 1 + len;
    };
    // 8 tiles of 64 x 64, 32 bits for each colour; the colour, 8 bits each; depth and stencil 0.
    packet(121, 1 << 46 | 64 << 24 | u128::from(TILES * 64) << 8, 8);
    packet(121, u128::from(clear.unwrap_or(0)) << 8 | 3, 8);
    packet(121, 2 << 6 | 1, 8);
    packet(121, 2, 8);
    packet(126, 1 << 2 | 1, 1);
    packet(123, GPU_MEMORY.start as u128, 4);
    packet(122, 1 << 44 | u128::from(TILES) << 32 | 1 << 24 | u128::from(TILES) << 16, 8);
    // Drops what is left of vertices.
    packet(19, 0, 0);
    for tile in 0..TILES {
        packet(124, u128::from(tile), 3);
        packet(26, 0, 0);
        packet(29, match store {
            // Line by line, 8 bits for each colour (27), colour 0.
            Some((address, pitch)) => u128::from(address) << 64 | u128::from(pitch) << 28 | 27 << 12,
            None => 8,
        }, 12);
        if clear.is_some() {
            packet(25, 3, 1);
        }
        packet(27, 0, 0);
    }
    packet(13, 0, 0);
    let memory = memory(GPU_MEMORY.start, list.len());
    memory.copy_from_slice(&list);
    mmu::clean(GPU_MEMORY.start, list.len());
    [GPU_MEMORY.start as u32, (GPU_MEMORY.start + at) as u32]
}

/// Does a list of `tiles`. False: it isn't done in time.
pub fn go_through([first, last]: [u32; 2]) -> bool {
    write(INTERRUPT_CLEAR, !0);
    forget_caches();
    write(RENDER_FIRST, first);
    write(RENDER_LAST, last);
    wait(|| read(INTERRUPT_STATUS) & RENDERED != 0) && clean_caches()
}

/// The chip still has the last tiles that it drew inside, and whoever stores one that it hasn't drawn gets those: nothing of that is for an app.
pub fn empty_tiles() -> bool {
    go_through(tiles(Some(0), None))
}

/// For the log.
fn state() -> String {
    format!("interrupts {:#x}, threads {:x?}, error {:#x}", read(INTERRUPT_STATUS), THREAD_STATUS.map(read), read(ERROR))
}

/// An app that draws keeps it so long after its last picture.
const LENT_US: u64 = 500_000;

/// Waits for the picture.
#[cfg(feature = "film")]
pub fn finish(gpu: &mut Gpu) -> bool {
    loop {
        match gpu.poll() {
            Progress::Busy => {}
            Progress::Done => return true,
            Progress::Failed => return false,
        }
    }
}

/// Before another kernel starts: the chip must not write into it.
pub fn stop() {
    if POWERED.load(Ordering::Relaxed) && !wait(|| THREAD_STATUS.iter().all(|&s| read(s) & THREAD_RUNS == 0)) {
        write(POWER_GRAFX, PASSWORD | read(POWER_GRAFX) & 0xFF_FFFF & !OUT_OF_RESET);
    }
}

/// Off and on again. False: it doesn't answer.
#[cfg(feature = "film-test")]
pub fn renew() -> bool {
    off();
    power()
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

/// What any bytes are.
pub trait Plain {}
impl Plain for u8 {}
impl Plain for u32 {}

/// Of the chip's memory, while it doesn't run.
pub fn memory<T: Plain>(address: usize, len: usize) -> &'static mut [T] {
    assert!(address >= GPU_MEMORY.start && address + len * size_of::<T>() <= GPU_MEMORY.end && address.is_multiple_of(align_of::<T>()));
    // SAFETY: nothing else uses this memory, any bytes are a T, and the callers let go of it before the next call.
    unsafe { core::slice::from_raw_parts_mut(address as *mut T, len) }
}

fn load(job: &Job) {
    for (address, size, content) in job.buffers() {
        let to = memory(address, size);
        to[..content.len()].copy_from_slice(content);
        to[content.len()..].fill(0);
        mmu::clean(address, size);
    }
}

fn patch(p: Patch) {
    memory(p.address, 4).copy_from_slice(&p.bytes);
    mmu::clean(p.address, 4);
}
