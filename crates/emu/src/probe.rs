//! A made-up system, to test that everything around a machine works with more than one. Never in a kernel for people.
//!
//! Its games are `PRB1` and four bytes: the first colour, red, green, blue, and what goes wrong as soon as F7 is held (`Trouble`). A sprite goes where the first
//! pad or the mouse says, the bar at the bottom shows the second one, a tone sounds while a button or a key is held. `SELECT` switches between 240
//! and 224 lines, as the machines after the C64 can do while a game runs. Another disk in the first of its two drives brings another colour, an
//! empty one is black. Writing the value `card/files` makes it read the last file of its folder, `video/wide` asks for another mode. A part of its memory is
//! computed by all processors there are.

use alloc::{boxed::Box, vec, vec::Vec};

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
    pub const KEY: u8 = 0x40;

    /// Where the kernel for the Pi has things (its heap.rs, mmu.rs).
    #[cfg(target_os = "none")]
    #[allow(unsafe_code)]
    fn wild(kind: u8) {
        use core::arch::asm;
        const ROOM: usize = 32 << 20;
        const KERNELS: usize = 0x2100_0000;
        const TRAY: usize = 0x1400_0000;
        const GPIO: usize = 0xFE20_0000;
        let here = core::hint::black_box(alloc::boxed::Box::new([0u32; 64]));
        let mine = &raw const *here as usize & !(ROOM - 1);
        // SAFETY: not at all: whoever runs this has to stop it.
        let write = |at: usize| unsafe { (at as *mut u64).write_volatile(0x5A5A_5A5A_5A5A_5A5A) };
        let read = |at: usize| _ = core::hint::black_box(unsafe { (at as *const u64).read_volatile() });
        let jump = |at: usize| unsafe { asm!("blr {}", in(reg) at, clobber_abi("C")) };
        match kind {
            11 => write(KERNELS + 0x100),
            12 => read(KERNELS + 0x100),
            // The room beside this one.
            13 => write(mine ^ ROOM | 0x2000),
            14 => read(mine ^ ROOM | 0x2000),
            // Its own data, nothing at all, and an address that no instruction can have.
            15 => jump(&raw const *here as usize),
            16 => jump(0x12_3456_7890),
            17 => jump(0x8_0002),
            // The program, what it was told, a device.
            18 => write(make as *const () as usize & !7),
            19 => write(TRAY),
            20 => write(GPIO),
            // Never to be stopped again.
            21 => unsafe { asm!("msr daifset, #2") },
            22 => unsafe { asm!("svc #77") },
            // All it has, and then it goes on as if nothing was. What comes of that is anybody's guess.
            23 => (mine..mine + ROOM).step_by(8).for_each(write),
            _ => {}
        }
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

    pub fn make(kind: u8) {
        match kind {
            PANIC => panic!("made to"),
            HANG => hang(),
            STACK => _ = core::hint::black_box(deeper(0)),
            MEMORY => {
                let mut all = alloc::vec::Vec::new();
                loop {
                    all.push(core::hint::black_box(alloc::vec![1u8; 1 << 20]));
                }
            }
            WILD..=HELPER_WILD => wild(kind),
            _ => {}
        }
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
        Ok(Self { id: sum(game.data()), disks, chips, memory: vec![0; MEMORY], rate: 0, trouble, high: game.option(crate::System::Probe, 0) == 1, wish: None, spoils: false, noise: 0 })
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
        Video { width: WIDTH, height: self.height(), clock: CLOCK, ticks: TICKS }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        self.run_frame_with(input, sound, &Alone);
    }

    fn run_frame_with(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>, crew: &dyn Crew) {
        let trouble = if input.keys.has(trouble::KEY) { self.trouble } else { 0 };
        if trouble != trouble::HELPER_WILD {
            trouble::make(trouble);
        }
        if matches!(trouble, trouble::HELPER_PANIC | trouble::HELPER_HANG | trouble::HELPER_WILD) {
            // The first job is for the core that asks, and lasts until the others have theirs.
            let begun = core::sync::atomic::AtomicBool::new(crew.hands() == 1);
            let mut wait = || {
                while !begun.load(core::sync::atomic::Ordering::Relaxed) {
                    core::hint::spin_loop();
                }
            };
            let mut crash = || {
                begun.store(true, core::sync::atomic::Ordering::Relaxed);
                trouble::make(if trouble == trouble::HELPER_WILD { trouble::WILD } else { trouble - 2 });
            };
            crew.work(&mut [&mut wait, &mut crash]);
        }
        if trouble == trouble::HELPER_MEMORY {
            trouble::memory_at_once(crew);
        }
        if trouble == trouble::SOUND {
            *sound = vec![[0; 2]; 2_000_000];
        }
        self.spoils |= trouble != 0;
        // The upper half; the lower one can be written by hand.
        let mut parts: Vec<_> = self.memory[MEMORY / 2..].chunks_mut(MEMORY / 8).zip(self.chips.frames..).map(|(part, seed)| move || stir(part, seed)).collect();
        crew.work(&mut parts.iter_mut().map(|p| p as Job).collect::<Vec<_>>());
        drop(parts);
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
            out.iter_mut().enumerate().filter(|(x, _)| c.pads[1] >> (x / 16) & 1 != 0).for_each(|(_, p)| *p = 0xFF_FFFF);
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
        self.wish.take()
    }

    fn told(&mut self, answer: &Told) {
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
            Value::fixed("lines", |c| if c.small { 224 } else { 240 }),
            Value::fixed("mouse", |c| c.mouse.into()),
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
