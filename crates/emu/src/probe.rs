//! A made-up system, to test that everything around a machine works with more than one. Never in a kernel for people.
//!
//! Its games are `PRB1` and four bytes: the first colour, red, green, blue, and what goes wrong as soon as F7 is held (`Trouble`). A sprite goes where the first
//! pad or the mouse says, the bar at the bottom shows the second one, a tone sounds while a button or a key is held. `SELECT` switches between 240
//! and 224 lines, as the machines after the C64 can do while a game runs. Another disk in the first of its two drives brings another colour, an
//! empty one is black. Writing the value `card/files` makes it read the last file of its folder, `video/wide` asks for another mode. A part of its memory is
//! computed by all processors there are.
//!
//! From kind 31 on it doesn't crash but behaves as badly as it may.

use alloc::{boxed::Box, format, vec, vec::Vec};
use core::task::Poll;

use luneo_beam_home::{Answer, Entry, Fault, Kind};

use crate::drives::{Doings, kinds};
use crate::inside::{Value, Values};
use crate::state::{self, Reader};
use crate::{Alone, Told, Wish, Crew, Error, Game, Input, Job, Inside, Machine, Pad, Progress, Video, sum};

const STATE: &[u8; 4] = b"PRB1";
/// The NES's: 60.0988 pictures a second.
const CLOCK: u32 = 1_789_773;
const TICKS: u32 = 29_781;
const WIDTH: usize = 256;
const MEMORY: usize = 0x800;
const SPRITE: u16 = 16;

#[derive(Clone)]
pub struct Probe {
    id: u64,
    /// The colours of its disks.
    disks: Vec<[u8; 3]>,
    chips: Chips,
    memory: Vec<u8>,
    rate: u32,
    trouble: u8,
    high: bool,
    wish: Option<Wish>,
    /// For `spoil`: it has begun, and any number.
    spoils: bool,
    noise: u32,
    hostile: Hostile,
    /// Of its own data: how much was read, and when that began.
    own: Option<(u64, u64)>,
}

/// Ways to crash, for the test that nothing else goes down with a machine.
mod trouble {
    pub const PANIC: u8 = 1;
    pub const HANG: u8 = 2;
    /// On a core that only helps.
    pub const HELPER_PANIC: u8 = 3;
    pub const HELPER_HANG: u8 = 4;
    pub const STACK: u8 = 5;
    pub const MEMORY: u8 = 6;
    /// Not while a picture is made, but when somebody looks into the memory.
    pub const LOOK: u8 = 7;
    /// Already when the game is loaded.
    pub const LOAD: u8 = 8;
    /// When another disk goes in.
    pub const INSERT: u8 = 9;
    /// A helper runs out of stack while it asks for memory, and the first core asks for some all the time, too.
    pub const HELPER_MEMORY: u8 = 10;
    /// From here on what only wrong machine code can do, see `wild`.
    pub const WILD: u8 = 11;
    /// The same by a core that helps.
    pub const HELPER_WILD: u8 = 24;
    /// Answers that nobody can have meant, see `spoil`: a fault of an unknown kind, a file of an unknown kind, one that ends too early,
    pub const FAULT: u8 = 25;
    pub const KIND: u8 = 26;
    pub const SHORT: u8 = 27;
    /// far too much sound, which is only left out,
    pub const SOUND: u8 = 28;
    /// a wrong byte somewhere in each of them, and nothing but any bytes.
    pub const BYTE: u8 = 29;
    pub const NOISE: u8 = 30;
    /// From here on nothing crashes, but hurts whoever isn't careful, from when F7 was held on (see `Probe::hurts`). Every answer takes a second,
    pub const SLOW: u8 = 31;
    /// all cores fight for the memory and the cache that they share: by writing, reading, zeroing, with locks, with barriers,
    pub const WRITES: u8 = 32;
    pub const BARRIERS: u8 = 36;
    /// the largest answers there may be, with every picture,
    pub const LARGE: u8 = 37;
    /// wishes for the names of all files, and for as much of one as there may be, with every picture,
    pub const NAMES: u8 = 38;
    pub const READS: u8 = 39;
    /// pictures that take 50 ms, and nearly as long as they may,
    pub const LATE: u8 = 40;
    pub const LATER: u8 = 41;
    /// another mode with every picture, and another size,
    pub const MODES: u8 = 42;
    pub const SIZES: u8 = 43;
    /// takes all of its room and gives it back,
    pub const ROOM: u8 = 44;
    /// never comes back from saving its state, or when somebody looks into it,
    pub const HANG_SAVE: u8 = 45;
    pub const HANG_LOOK: u8 = 46;
    /// the longest folder with the longest names,
    pub const ENTRIES: u8 = 47;
    /// an option that changes with every picture.
    pub const OPTIONS: u8 = 48;
    /// More wrong machine code, for one that is an app from a file: it writes to a constant, jumps into one, and reads the kernel's program and
    /// its own room where that is in RAM.
    pub const CONSTANT: u8 = 49;
    pub const OWN_RAM: u8 = 52;
    /// Runs code that it has written into the end of its room: only a room with memory for code lets it,
    pub const CODE: u8 = 53;
    /// throws what isn't its own out of the caches, and its own all the time (that crashes nobody).
    pub const CACHES: u8 = 54;
    pub const FLUSHES: u8 = 55;
    /// An app that makes code runs some from the memory that it has for that; that is all right, too.
    pub const MADE: u8 = 56;
    /// It reads all of its own data, and says how many KB of it were right and how many ms that took, instead of what is on the card. In the
    /// data each four bytes are their own number.
    pub const DATA: u8 = 57;
    /// Lets the graphics chip draw, which only an app may that says so: first all is right, and it goes on; then the chip writes into the kernel's memory,
    /// takes its list from there, never gets done, writes into the app's own program; the jobs are the kernel's; it takes a tile that
    /// it hasn't drawn, and nothing of whoever drew before may be in there; a processor that only helps asks for it.
    pub const DRAWS: u8 = 58;
    pub const TAKES_TILES: u8 = 64;
    pub const HELPER_DRAWS: u8 = 65;
    /// Nothing bad at all: each picture has one colour, and never that of the one before.
    pub const COLOURS: u8 = 66;
    /// It asks for random numbers twice, and says how often it got some and how many bytes were others than before, instead of what is on the card.
    pub const RANDOM: u8 = 67;
    /// It writes far down on its stack and leaves the most of it alone; and it reads there, where nothing of whoever was before may be.
    pub const LEAVES: u8 = 68;
    pub const FINDS: u8 = 69;
    pub const KEY: u8 = 0x40;

    #[cfg(target_os = "none")]
    #[allow(unsafe_code)]
    pub fn micros() -> u64 {
        let (count, frequency): (u64, u64);
        // SAFETY: only reads the counter, which guests may.
        unsafe { core::arch::asm!("isb", "mrs {}, cntpct_el0", "mrs {}, cntfrq_el0", out(reg) count, out(reg) frequency, options(nostack)) };
        (count as u128 * 1_000_000 / frequency as u128) as u64
    }

    /// On the PC nobody waits.
    #[cfg(not(target_os = "none"))]
    pub fn micros() -> u64 {
        u64::MAX / 2
    }

    pub fn wait(us: u64) {
        let end = micros() + if cfg!(target_os = "none") { us } else { 0 };
        while micros() < end {
            core::hint::spin_loop();
        }
    }

    /// Most of a picture on every core.
    pub fn hammer(kind: u8, crew: &dyn crate::Crew) {
        // Together far more than the cache of 1 MB that all cores share.
        const LINES: usize = (2 << 20) / 64;
        let lock = core::sync::atomic::AtomicU32::new(0);
        let mut all = alloc::vec![[0u64; 8]; 3 * LINES];
        let end = micros() + if cfg!(target_os = "none") { 14_000 } else { 0 };
        let mut parts: alloc::vec::Vec<_> = all.chunks_mut(LINES).map(|part| {
            let lock = &lock;
            move || {
                while micros() < end {
                    blow(kind, part, lock);
                }
            }
        }).collect();
        crew.work(&mut parts.iter_mut().map(|p| p as crate::Job).collect::<alloc::vec::Vec<_>>());
    }

    #[allow(unsafe_code)]
    fn blow(kind: u8, part: &mut [[u64; 8]], lock: &core::sync::atomic::AtomicU32) {
        use core::hint::black_box;
        match kind - WRITES {
            0 => part.iter_mut().for_each(|line| line[0] = black_box(line.as_ptr() as u64)),
            1 => _ = black_box(part.iter().fold(0, |sum, line| sum ^ black_box(line[0]))),
            2 => {
                #[cfg(target_os = "none")]
                for line in part.iter_mut() {
                    // SAFETY: 64 bytes at once, and all of `part` are zeros already.
                    unsafe { core::arch::asm!("dc zva, {}", in(reg) line.as_mut_ptr(), options(nostack)) };
                }
                #[cfg(not(target_os = "none"))]
                part.fill([0; 8]);
            }
            3 => (0..1000).for_each(|_| _ = lock.fetch_add(1, core::sync::atomic::Ordering::SeqCst)),
            _ => {
                for line in part.iter_mut().take(1000) {
                    line[0] = 1;
                    #[cfg(target_os = "none")]
                    // SAFETY: only waits for the memory.
                    unsafe {
                        core::arch::asm!("dsb sy", options(nostack))
                    };
                }
            }
        }
    }

    /// Its own memory out of all caches, and instructions out of theirs, most of a picture on every core.
    pub fn flush(crew: &dyn crate::Crew) {
        let mut all = alloc::vec![[1u64; 8]; 3 << 12];
        let end = micros() + if cfg!(target_os = "none") { 14_000 } else { 0 };
        let mut parts: alloc::vec::Vec<_> = all.chunks_mut(1 << 12).map(|part| {
            move || {
                while micros() < end {
                    for line in part.iter_mut() {
                        line[0] += 1;
                        #[cfg(target_os = "none")]
                        #[allow(unsafe_code)]
                        // SAFETY: caches change nothing that a program sees.
                        unsafe {
                            core::arch::asm!("dc civac, {0}", "ic ivau, {0}", in(reg) line.as_ptr(), options(nostack))
                        };
                    }
                }
            }
        }).collect();
        crew.work(&mut parts.iter_mut().map(|p| p as crate::Job).collect::<alloc::vec::Vec<_>>());
    }

    /// All that there is, and back again.
    pub fn whole_room() {
        let mut all = alloc::vec::Vec::new();
        for _ in 0..24 {
            all.push(core::hint::black_box(alloc::vec![1u8; 1 << 20]));
        }
        drop(all);
        let small: alloc::vec::Vec<_> = (0..20_000).map(|n| core::hint::black_box(alloc::boxed::Box::new([n; 4]))).collect();
        drop(small);
    }

    /// Where the kernel for the Pi has things (its heap.rs, mmu.rs).
    #[cfg(target_os = "none")]
    #[allow(unsafe_code)]
    fn wild(kind: u8) {
        use core::arch::asm;
        const KERNELS: usize = 0x2100_0000;
        const TRAY: usize = 0x1400_0000;
        const GPIO: usize = 0xFE20_0000;
        let here = core::hint::black_box(alloc::boxed::Box::new([0u32; 64]));
        // An app from a file has a larger room, at an address of its own.
        const APP: usize = 0x2_0000_0000;
        let at = &raw const *here as usize;
        let (mine, room) = if at >= APP { (APP, 128 << 20) } else { (at & !((32 << 20) - 1), 32 << 20) };
        static RET: [u64; 4] = [0xD65F_03C0; 4];
        // SAFETY: not at all: whoever runs this has to stop it.
        let write = |at: usize| unsafe { (at as *mut u64).write_volatile(0x5A5A_5A5A_5A5A_5A5A) };
        let read = |at: usize| _ = core::hint::black_box(unsafe { (at as *const u64).read_volatile() });
        let jump = |at: usize| unsafe { asm!("blr {}", in(reg) at, clobber_abi("C")) };
        match kind {
            11 => write(KERNELS + 0x100),
            12 => read(KERNELS + 0x100),
            // The room beside this one.
            13 => write(mine ^ room | 0x2000),
            14 => read(mine ^ room | 0x2000),
            // Its own data, nothing at all, and an address that no instruction can have.
            15 => jump(at),
            16 => jump(0x12_3456_7890),
            17 => jump(0x8_0002),
            // The program, what it was told, a device.
            18 => write(make as *const () as usize & !7),
            19 => write(TRAY),
            20 => write(GPIO),
            // Never to be stopped again.
            21 => unsafe { asm!("msr daifset, #2") },
            22 => unsafe { asm!("svc #77") },
            // All it has, from its data on, and then it goes on as if nothing was. What comes of that is anybody's guess.
            23 => (if mine == APP { at & !0x1F_FFFF } else { mine }..mine + room).step_by(8).for_each(write),
            CONSTANT => write(&raw const RET as usize),
            50 => jump(&raw const RET as usize),
            51 => read(0x8_0000),
            OWN_RAM => read(0x6000_0000),
            CODE | MADE => {
                // Before the two pictures of an app.
                let at = mine + room - 64 - if kind == MADE { 4 << 20 } else { 0 };
                // SAFETY: `ret`, in a room that is lost if it isn't allowed.
                unsafe {
                    (at as *mut u32).write_volatile(0xD65F_03C0);
                    asm!("dc cvau, {0}", "dsb ish", "ic ivau, {0}", "dsb ish", "isb", in(reg) at, options(nostack));
                }
                jump(at);
            }
            DRAWS..=TAKES_TILES => draws(kind, KERNELS),
            CACHES => unsafe { asm!("dc civac, {}", in(reg) KERNELS + 0x100) },
            _ => {}
        }
    }

    /// One tile of 64 x 64, emptied and written to `to`.
    #[cfg(target_os = "none")]
    #[allow(unsafe_code)]
    fn draws(kind: u8, kernels: usize) {
        use core::arch::asm;
        const BIN: usize = 0;
        const RENDER: usize = 0x100;
        const NEVER: usize = 0x200;
        const STATE: usize = 0x1000;
        const PICTURE: usize = 0x2000;
        const LISTS: usize = 0x1_0000;
        const COLOUR: u32 = 0xFF20_4060;
        #[repr(C, align(4096))]
        struct Room([u32; 0x3_0000 / 4]);
        let mut room = alloc::vec![0u8; size_of::<Room>() + 4096];
        let skip = room.as_ptr().align_offset(4096);
        let room = &mut room[skip..skip + size_of::<Room>()];
        // So it shows that the chip has written there.
        room[PICTURE..PICTURE + 64 * 64 * 4].fill(0x11);
        // The chip sees the room as the lowest 32 bits of these addresses have it.
        let base = room.as_ptr() as u32;
        let mut put = |mut at: usize, packets: &[(u8, u128, usize)]| {
            for &(code, value, len) in packets {
                room[at] = code;
                room[at + 1..at + 1 + len].copy_from_slice(&value.to_le_bytes()[..len]);
                at += 1 + len;
            }
            base + at as u32
        };
        let to = match kind {
            59 => kernels as u32,
            62 => 0,
            _ => base + PICTURE as u32,
        };
        // Codes as in `crates/scene/src/list.rs`: 64 x 64 pixels, no corners.
        let binned = put(BIN, &[(119, 0, 1), (120, 63 << 48 | 63 << 32 | 1 << 2, 8), (19, 0, 0), (92, 0, 4), (6, 0, 0), (4, 0, 0)]);
        let takes = kind == TAKES_TILES;
        // The last but one empties it.
        let tile = |store| [(124, 0, 3), (26, 0, 0), (29, store, 12), if takes { (1, 0, 0) } else { (25, 3, 1) }, (27, 0, 0)];
        let mut render = alloc::vec![
            (121, 1 << 46 | 64 << 24 | 64 << 8, 8), (121, u128::from(COLOUR) << 8 | 3, 8), (121, 2 << 6 | 1, 8), (121, 2, 8), (126, 1 << 2 | 1, 1),
            (123, u128::from(base + LISTS as u32), 4), (122, 1 << 44 | 1 << 32 | 1 << 24 | 1 << 16, 8), (19, 0, 0),
        ];
        render.extend(tile(8));
        render.extend(tile(u128::from(to) << 64 | 256 << 28 | 27 << 12));
        render.push((13, 0, 0));
        let rendered = put(RENDER, &render);
        // Nothing, for ever.
        put(NEVER, &[(1, 0x0101_0101_0101, 6)]);
        let bin = match kind {
            60 => [kernels as u32, kernels as u32 + 64],
            61 => [base + NEVER as u32, base + NEVER as u32 + 7],
            _ => [base + BIN as u32, binned],
        };
        // Not on the stack, which isn't in the room.
        let job = alloc::boxed::Box::new(crate::Draw { bin, render: [base + RENDER as u32, rendered], lists: [base + LISTS as u32, 0x1_0000], more: [base + 2 * LISTS as u32, 0x1_0000], state: base + STATE as u32 });
        let share = |room: &[u8]| {
            for line in room.chunks(64) {
                // SAFETY: changes nothing that a program sees.
                unsafe { asm!("dc civac, {}", in(reg) line.as_ptr(), options(nostack)) };
            }
            // SAFETY: only waits.
            unsafe { asm!("dsb sy", options(nostack)) };
        };
        share(room);
        let jobs = if kind == 63 { kernels } else { &raw const *job as usize };
        // SAFETY: the kernel only reads the job, and whoever does it wrong is ended.
        unsafe { asm!("svc #2", in("x0") jobs, in("x1") 1, clobber_abi("C")) };
        share(room);
        let wanted = if takes { 0 } else { COLOUR };
        let other = room[PICTURE..PICTURE + 64 * 64 * 4].as_chunks().0.iter().map(|p| u32::from_le_bytes(*p)).filter(|p| *p != wanted);
        panic!("{} pixels aren't what the chip should have drawn", other.count());
    }

    #[cfg(not(target_os = "none"))]
    fn wild(_: u8) {}

    pub fn hang() -> ! {
        loop {
            core::hint::black_box(());
        }
    }

    fn deeper(n: u64) -> u64 {
        let all = core::hint::black_box([n; 64]);
        if all[63] == u64::MAX { 0 } else { deeper(n + 1).wrapping_add(all[(n % 64) as usize]) }
    }

    /// Small steps, so that it may well end in the middle of the memory's own business.
    fn deeper_with_memory(n: u64) -> u64 {
        let one = core::hint::black_box((alloc::boxed::Box::new(n), [n; 24]));
        if *one.0 == u64::MAX { 0 } else { deeper_with_memory(n + 1).wrapping_add(one.1[(n % 24) as usize]) }
    }

    /// On two cores.
    pub fn memory_at_once(crew: &dyn crate::Crew) {
        let mut ask = || loop {
            drop(core::hint::black_box(alloc::vec![1u8; 100]));
        };
        let mut crash = || _ = core::hint::black_box(deeper_with_memory(0));
        crew.work(&mut [&mut ask, &mut crash]);
    }

    /// 1 MB down on its stack: only the end of it is ever used by others.
    #[allow(unsafe_code)]
    fn far_down(leaves: bool) {
        let here = 0u64;
        let deep = (&raw const here).wrapping_byte_sub(1 << 20).cast_mut();
        for i in 0..512 {
            // SAFETY: of its stack, which has 2 MB, and nobody else is there.
            let at = unsafe { deep.add(i) };
            if leaves {
                // SAFETY: as above.
                unsafe { at.write_volatile(0x5EC2_E700 + i as u64) };
            } else {
                // SAFETY: as above.
                let was = unsafe { at.read_volatile() };
                assert!(was == 0, "found {was:#x} of somebody else's");
            }
        }
    }

    pub fn make(kind: u8) {
        match kind {
            PANIC => panic!("made to"),
            HANG => hang(),
            LEAVES | FINDS => far_down(kind == LEAVES),
            STACK => _ = core::hint::black_box(deeper(0)),
            MEMORY => {
                let mut all = alloc::vec::Vec::new();
                loop {
                    all.push(core::hint::black_box(alloc::vec![1u8; 1 << 20]));
                }
            }
            WILD..=HELPER_WILD | CONSTANT..=OWN_RAM | CODE | CACHES | MADE | DRAWS..=TAKES_TILES => wild(kind),
            _ => {}
        }
    }
}

/// What somebody sees who looks into one that hurts.
#[derive(Clone, Default)]
struct Hostile {
    kind: u8,
}

impl Hostile {
    fn answer(&self) {
        match self.kind {
            trouble::HANG_LOOK => trouble::hang(),
            trouble::SLOW => trouble::wait(1_000_000),
            _ => {}
        }
    }
}

impl Inside for Hostile {
    fn list(&mut self, _: &str) -> Answer<Vec<Entry>> {
        self.answer();
        let (count, len) = if self.kind == trouble::ENTRIES { (4096, 4000) } else { (3, 8) };
        let entry = |n| Entry { name: format!("{n:0len$}"), kind: Kind::File, size: 1, time: 0 };
        Poll::Ready(Ok((0..count).map(|n| if n % 4 == 0 { entry(n) } else { Entry { name: format!("{n:0200}"), ..entry(0) } }).collect()))
    }

    fn entry(&mut self, _: &str) -> Answer<Entry> {
        self.answer();
        Poll::Ready(Ok(Entry { name: "slow".into(), kind: Kind::Folder, size: 0, time: 0 }))
    }

    fn read(&mut self, _: &str, _: u64, buffer: &mut [u8]) -> Answer<usize> {
        self.answer();
        buffer.fill(b'x');
        Poll::Ready(Ok(buffer.len()))
    }

    fn write(&mut self, _: &str, _: u64, _: &[u8]) -> Answer<()> {
        self.answer();
        Poll::Ready(Err(Fault::ReadOnly))
    }

    fn remove(&mut self, _: &str) -> Answer<()> {
        Poll::Ready(Err(Fault::ReadOnly))
    }

    fn rename(&mut self, _: &str, _: &str) -> Answer<()> {
        Poll::Ready(Err(Fault::ReadOnly))
    }

    fn room(&mut self, _: &str) -> Answer<(u64, u64)> {
        self.answer();
        Poll::Ready(Ok((0, 1)))
    }
}

#[derive(Clone, Default)]
pub struct Chips {
    colour: [u8; 3],
    x: u16,
    y: u16,
    /// What was held in the last picture.
    pads: [u16; 2],
    key: u8,
    small: bool,
    /// Processors that worked at the last picture.
    hands: u8,
    /// In its drives, from 1; 0: none.
    disks: [u8; 2],
    /// Of the folder on the card: how many there are, and the size of the last one as it was read.
    files: u16,
    bytes: u16,
    look: bool,
    wide: bool,
    /// Buttons of the mouse.
    mouse: u8,
    frames: u32,
    /// Where the tone is, of 0x1_0000.
    phase: u16,
    /// Samples of the last pictures that didn't come out even.
    rest: u32,
}

impl Probe {
    pub fn load(game: &Game) -> Result<Self, Error> {
        let colour = |data: &&[u8]| match data.strip_prefix(STATE) {
            Some(&[red, green, blue, trouble]) => Ok(([red, green, blue], trouble)),
            _ => Err(Error::Game("not a game for the probe".into())),
        };
        let disks = game.disks.iter().map(colour).collect::<Result<Vec<_>, _>>()?;
        let &(colour, trouble) = disks.get(game.first).ok_or(Error::Game("no disk".into()))?;
        assert!(trouble != trouble::LOAD, "made to");
        let disks = disks.into_iter().map(|(colour, _)| colour).collect();
        let chips = Chips { colour, disks: [game.first as u8 + 1, 0], x: 120, y: 100, ..Chips::default() };
        Ok(Self { id: sum(game.data()), disks, chips, memory: vec![0; MEMORY], rate: 0, trouble, high: game.option(crate::System::Probe, 0) == 1, wish: None, spoils: false, noise: 0, hostile: Hostile::default(), own: None })
    }

    /// The kind of its trouble if that began and is one that hurts.
    fn hurts(&self) -> u8 {
        if self.spoils && self.trouble >= trouble::SLOW { self.trouble } else { 0 }
    }

    /// Before each picture.
    fn hurt(&mut self, sound: &mut Vec<[i16; 2]>, crew: &dyn Crew) {
        let kind = self.hurts();
        self.hostile.kind = kind;
        match kind {
            trouble::WRITES..=trouble::BARRIERS => trouble::hammer(kind, crew),
            trouble::LARGE => {
                sound.resize(crate::answer::MOST_SOUND, [0; 2]);
                self.wish = Some(Wish::Write { file: "x".repeat(crate::answer::MOST_TEXT), from: 0, data: vec![1; crate::MOST] });
            }
            trouble::NAMES => self.wish = Some(Wish::Names),
            // Of the last file there, whatever that is: it is in the folder with this one.
            trouble::READS => self.wish = Some(Wish::Read { file: "large.prb".into(), from: 0, len: crate::MOST }),
            trouble::LATE => trouble::wait(50_000),
            trouble::LATER => trouble::wait(4_600_000),
            trouble::MODES => self.chips.wide ^= true,
            trouble::SIZES => self.chips.small ^= true,
            trouble::ROOM => trouble::whole_room(),
            trouble::FLUSHES => trouble::flush(crew),
            trouble::COLOURS => {
                self.chips.colour = [0; 3];
                self.chips.colour[self.chips.frames as usize % 3] = 0xFF;
            }
            trouble::RANDOM if self.own.is_none() => (self.own, self.wish, self.chips.files) = (Some((0, 0)), Some(Wish::Noise), 0),
            trouble::DATA if self.own.is_none() => {
                self.own = Some((0, trouble::micros()));
                self.wish = Some(Wish::Read { file: crate::DATA.into(), from: 0, len: crate::MOST });
            }
            _ => {}
        }
    }

    fn height(&self) -> usize {
        if self.chips.small { 224 } else { 240 }
    }
}

/// Something that takes a moment and depends on everything before.
fn stir(part: &mut [u8], seed: u32) {
    let mut n = seed | 1;
    for _ in 0..8 {
        for b in part.iter_mut() {
            n = n.wrapping_mul(0x9E37_79B1).rotate_left(5) ^ *b as u32;
            *b = n as u8;
        }
    }
}

impl Machine for Probe {
    fn video(&self) -> Video {
        if self.hurts() == trouble::SLOW {
            trouble::wait(1_000_000);
        }
        if self.hurts() == trouble::LARGE {
            let (width, height) = crate::answer::LARGEST_PICTURE;
            return Video { width, height, clock: CLOCK, ticks: TICKS };
        }
        Video { width: WIDTH, height: self.height(), clock: CLOCK, ticks: TICKS }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        self.run_frame_with(input, sound, &Alone);
    }

    fn run_frame_with(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>, crew: &dyn Crew) {
        let trouble = if input.keys.has(trouble::KEY) { self.trouble } else { 0 };
        if !matches!(trouble, trouble::HELPER_WILD | trouble::HELPER_DRAWS) {
            trouble::make(trouble);
        }
        if matches!(trouble, trouble::HELPER_PANIC | trouble::HELPER_HANG | trouble::HELPER_WILD | trouble::HELPER_DRAWS) {
            // The first job is for the core that asks, and lasts until the others have theirs.
            let begun = core::sync::atomic::AtomicBool::new(crew.hands() == 1);
            let mut wait = || {
                while !begun.load(core::sync::atomic::Ordering::Relaxed) {
                    core::hint::spin_loop();
                }
            };
            let mut crash = || {
                begun.store(true, core::sync::atomic::Ordering::Relaxed);
                trouble::make(match trouble {
                    trouble::HELPER_WILD => trouble::WILD,
                    trouble::HELPER_DRAWS => trouble::DRAWS,
                    _ => trouble - 2,
                });
            };
            crew.work(&mut [&mut wait, &mut crash]);
        }
        if trouble == trouble::HELPER_MEMORY {
            trouble::memory_at_once(crew);
        }
        if trouble == trouble::SOUND {
            *sound = vec![[0; 2]; 1_000_000];
        }
        self.spoils |= trouble != 0;
        self.hurt(sound, crew);
        // The upper half; the lower one can be written by hand.
        let mut parts: Vec<_> = self.memory[MEMORY / 2..].chunks_mut(MEMORY / 8).zip(self.chips.frames..).map(|(part, seed)| move || stir(part, seed)).collect();
        crew.work(&mut parts.iter_mut().map(|p| p as Job).collect::<Vec<_>>());
        drop(parts);
        self.chips.hands = crew.hands() as u8;
        let c = &mut self.chips;
        let [first, second] = input.pads;
        let step = |now: u16, less, more| now.saturating_add(2 * first.has(more) as u16).saturating_sub(2 * first.has(less) as u16);
        (c.x, c.y) = (step(c.x, Pad::LEFT, Pad::RIGHT), step(c.y, Pad::UP, Pad::DOWN));
        let m = input.mouse;
        (c.x, c.y) = (c.x.saturating_add_signed(m.x).min(WIDTH as u16 - SPRITE), c.y.saturating_add_signed(m.y).min(200));
        c.mouse = m.left as u8 | (m.right as u8) << 1 | (m.middle as u8) << 2;
        c.small ^= first.has(Pad::SELECT) && !Pad(c.pads[0]).has(Pad::SELECT);
        if core::mem::take(&mut c.look) {
            self.wish = Some(Wish::Names);
        }
        c.pads = [first.0, second.0];
        c.key = (0..=u8::MAX).find(|k| input.keys.has(*k)).unwrap_or(0);
        self.memory[c.frames as usize % (MEMORY / 2)] = c.key ^ first.0 as u8;
        c.frames = c.frames.wrapping_add(1);

        let all = c.rest as u64 + self.rate as u64 * TICKS as u64;
        c.rest = (all % CLOCK as u64) as u32;
        if self.rate == 0 {
            c.rest = 0;
            return;
        }
        let tone = if c.key != 0 { 200 + 10 * c.key as u32 } else if first.0 | second.0 >= 16 { 440 } else { 0 };
        let step = ((tone << self.high as u32) * 0x1_0000 / self.rate) as u16;
        for _ in 0..all / CLOCK as u64 {
            c.phase = c.phase.wrapping_add(step);
            let now = if tone == 0 { 0 } else if c.phase < 0x8000 { 4000 } else { -4000 };
            sound.push([now, now]);
        }
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        let c = &self.chips;
        let [red, green, blue] = c.colour;
        out.fill(u32::from_be_bytes([0, red, green, blue]));
        if (c.y as usize..(c.y + SPRITE) as usize).contains(&y) {
            // Every button has a colour of its own.
            out[c.x as usize..][..SPRITE as usize].fill(0xFF_FFFF ^ ((c.pads[0] as u32 >> 4) * 0x01_0305) ^ (c.mouse as u32 * 0x10_0000));
        }
        if y >= self.height() - 8 {
            out.iter_mut().enumerate().filter(|(x, _)| c.pads[1] >> (x / 16 % 16) & 1 != 0).for_each(|(_, p)| *p = 0xFF_FFFF);
        }
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
    }

    fn progress(&self) -> &Progress {
        &Progress::Running
    }

    fn spoil(&mut self, answer: &mut Vec<u8>) {
        let mut any = || {
            self.noise = self.noise.wrapping_mul(0x9E37_79B1).rotate_left(11) ^ self.chips.frames ^ 0x5A5A;
            self.noise as usize
        };
        match (self.trouble, &mut answer[..]) {
            // Whether there is a machine, whether it is ready, whether all went well; then the kind of the fault, or how many files there are.
            (trouble::FAULT, [1, 1, 0, kind]) => *kind = 200,
            (trouble::KIND, [1, 1, 1, _, _, _, _, _, _, _, _, kind, ..]) => *kind = 90,
            (trouble::SHORT, [.., _]) if self.spoils => _ = answer.pop(),
            (trouble::BYTE, all @ [_, ..]) if self.spoils => {
                let at = any() % all.len();
                all[at] = any() as u8;
            }
            (trouble::NOISE, all) if self.spoils => all.iter_mut().for_each(|b| *b = any() as u8),
            _ => {}
        }
    }

    fn drives(&self) -> usize {
        2
    }

    fn disk(&self, drive: usize) -> Option<usize> {
        (*self.chips.disks.get(drive)? as usize).checked_sub(1)
    }

    fn insert(&mut self, drive: usize, disk: Option<usize>) -> bool {
        assert!(self.trouble != trouble::INSERT, "made to");
        self.spoils = true;
        if drive > 1 || disk.is_some_and(|d| d >= self.disks.len()) {
            return false;
        }
        let (c, new) = (&mut self.chips, disk.map_or(0, |d| d as u8 + 1));
        let before = c.disks[0];
        c.disks.iter_mut().filter(|d| **d == new).for_each(|d| *d = 0);
        c.disks[drive] = new;
        if c.disks[0] != before {
            c.colour = (c.disks[0] as usize).checked_sub(1).map_or([0; 3], |d| self.disks[d]);
        }
        true
    }

    /// It reads one track after the other from the first drive, for a while. More than this a system needn't say.
    fn drives_did(&mut self, doings: &mut Doings) {
        let now = self.chips.frames.min(100);
        doings.drive(0, &kinds::AMIGA, now < 100, now as u16 / 4);
    }

    fn screen(&self) -> Option<&'static str> {
        self.chips.wide.then_some("240p60-384")
    }

    fn wants(&mut self) -> Option<Wish> {
        if self.hurts() == trouble::SLOW {
            trouble::wait(1_000_000);
        }
        self.wish.take()
    }

    fn option(&self, i: usize) -> Option<usize> {
        (i == 0 && self.hurts() == trouble::OPTIONS).then_some(self.chips.frames as usize % 2)
    }

    fn told(&mut self, answer: &Told) {
        if self.hurts() == trouble::DATA
            && let (Some((done, since)), Told::Read(data)) = (&mut self.own, answer)
        {
            let right = data.as_chunks::<4>().0.iter().zip(*done / 4..).take_while(|(b, n)| **b == (*n as u32).to_le_bytes()).count() as u64 * 4;
            *done += right;
            (self.chips.bytes, self.chips.files) = ((*done >> 10) as u16, ((trouble::micros() - *since) / 1000).min(u16::MAX as u64) as u16);
            if right == crate::MOST as u64 {
                self.wish = Some(Wish::Read { file: crate::DATA.into(), from: *done, len: crate::MOST });
            }
        }
        if self.hurts() == trouble::RANDOM
            && let Told::Noise(noise) = answer
        {
            let last = &mut self.memory[..noise.len()];
            self.chips.bytes = last.iter().zip(noise).filter(|(a, b)| a != b).count() as u16;
            last.copy_from_slice(noise);
            self.chips.files += 1;
            self.wish = (self.chips.files < 2).then_some(Wish::Noise);
        }
        if self.hurts() != 0 {
            return;
        }
        match answer {
            Told::Names(names) => {
                (self.chips.files, self.chips.bytes) = (names.len() as u16, 0);
                self.wish = names.last().map(|(name, _)| Wish::Read { file: name.clone(), from: 0, len: 100 });
            }
            Told::Read(data) => self.chips.bytes = data.len() as u16,
            _ => {}
        }
    }

    fn save_state(&mut self) -> Vec<u8> {
        match self.hurts() {
            trouble::SLOW => trouble::wait(1_000_000),
            trouble::HANG_SAVE => trouble::hang(),
            _ => {}
        }
        let c = &self.chips;
        let mut out = state::begin(STATE, self.id);
        out.extend(c.colour);
        [c.x, c.y, c.pads[0], c.pads[1], c.phase].iter().for_each(|n| out.extend(n.to_le_bytes()));
        out.extend([c.key, c.small as u8, c.disks[0], c.disks[1], c.wide as u8, c.mouse]);
        [c.frames, c.rest].iter().for_each(|n| out.extend(n.to_le_bytes()));
        out.extend(&self.memory);
        state::finish(out)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let mut r = Reader(state::open(state, STATE, self.id)?);
        let mut c = Chips { colour: [r.byte()?, r.byte()?, r.byte()?], ..Chips::default() };
        let mut short = || Ok::<_, Error>(u16::from_le_bytes([r.byte()?, r.byte()?]));
        (c.x, c.y, c.pads, c.phase) = (short()?, short()?, [short()?, short()?], short()?);
        (c.key, c.small, c.disks, c.wide, c.mouse) = (r.byte()?, r.byte()? != 0, [r.byte()?, r.byte()?], r.byte()? != 0, r.byte()?);
        (c.frames, c.rest) = (r.number()?, r.number()?);
        if c.x > WIDTH as u16 - SPRITE || c.y > 200 || r.0.len() != MEMORY || c.disks.iter().any(|d| *d as usize > self.disks.len()) {
            return Err(Error::State);
        }
        // Only now, so that a bad one changes nothing.
        self.memory.copy_from_slice(r.0);
        self.chips = c;
        Ok(())
    }

    fn inside(&mut self) -> &mut dyn Inside {
        if matches!(self.hurts(), trouble::SLOW | trouble::HANG_LOOK | trouble::ENTRIES) {
            return &mut self.hostile;
        }
        self
    }

    fn copy(&self) -> Box<dyn Machine> {
        Box::new(self.clone())
    }
}

impl Values for Probe {
    type Chips = Chips;
    const FOLDERS: &'static [(&'static str, &'static [Value<Chips>])] = &[(
        "card",
        &[Value::fixed("bytes", |c| c.bytes.into()), Value::new("files", 1, |c| c.files.into(), |c, _| c.look = true)],
    ), (
        "video",
        &[
            Value::fixed("hands", |c| c.hands.into()),
            Value::fixed("key", |c| c.key.into()),
            Value::fixed("lines", |c| if c.small { 224 } else { 240 }),
            Value::fixed("mouse", |c| c.mouse.into()),
            Value::fixed("pad", |c| c.pads[0].into()),
            Value::new("red", 255, |c| c.colour[0].into(), |c, v| c.colour[0] = v as u8),
            Value::new("small", 1, |c| c.small.into(), |c, v| c.small = v != 0),
            Value::new("wide", 1, |c| c.wide.into(), |c, v| c.wide = v != 0),
            Value::new("x", WIDTH as u16 - SPRITE, |c| c.x.into(), |c, v| c.x = v),
        ],
    )];
    const MEMORY: usize = MEMORY;

    fn chips(&self) -> &Chips {
        &self.chips
    }

    fn chips_mut(&mut self) -> &mut Chips {
        &mut self.chips
    }

    fn look(&mut self, from: usize, out: &mut [u8]) {
        assert!(self.trouble != trouble::LOOK, "made to");
        out.copy_from_slice(&self.memory[from..][..out.len()]);
    }

    fn poke(&mut self, address: usize, value: u8) {
        self.memory[address] = value;
    }
}
