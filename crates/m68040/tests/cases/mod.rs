//! Made-up cases: a few instructions with registers and memory, many of them in one image of memory with a program that does one after
//! another and writes down what came of it. The same image runs here and in another emulator; afterwards both must be the same.
//!
//! Nobody has to say which instructions are harmless: each one is tried first, on a processor that only has the memory of its own case.

#![allow(dead_code)]

use luneo_beam_m68040::float::Float;
use luneo_beam_m68040::{After, Bus, Cpu, Map};

/// Where the image has what.
pub const SLOTS: u32 = 0x10_0000;
pub const SLOT: u32 = 0x1000;
pub const PER_IMAGE: usize = 2048;
pub const BYTES: usize = SLOTS as usize + PER_IMAGE * SLOT as usize;
const RUNNER: u32 = 0x400;
pub const CURRENT: u32 = 0x600;
pub const END: u32 = 0x604;
const KEPT: u32 = 0x608;
const EMPTY: u32 = 0x60C;
pub const DONE: u32 = 0x610;
const FRAME: u32 = 0x620;
pub const MAGIC: u32 = 0x600D_F00D;
const STACK: u32 = 0x3000;
/// Everybody may read here, and write there.
const READ: u32 = 0x4000;
const WRITE: u32 = 0x5000;
/// In a slot.
const CODE: u32 = 0x100;
const DATA: u32 = 0x400;
const DATA_END: u32 = 0xC00;
const IN: u32 = 0xC00;
pub const OUT: u32 = 0xE00;
/// In the records: D0 to A6, A7 of the supervisor, that of the user, three registers of the FPU, its numbers; then PC and SR, or the stack.
pub const USP: u32 = 64;
pub const CONTROL: u32 = 68;
pub const NUMBERS: u32 = 80;
pub const REST: u32 = 176;
/// Before a case: root pointers of the supervisor and the user, TC, SFC and DFC. After it: MMUSR.
const SYSTEM: u32 = 200;
const STATUS: u32 = 240;
/// For the MMU: tables and pages, and where the first case has its own. The addresses from VIRTUAL on go through the tables.
const EXTRA: u32 = 0x8000;
const EXTRAS: u32 = 0x20_0000;
const VIRTUAL: u32 = 0x8000_0000;
/// In that memory: two root tables, tables of the second level, pages of descriptors, and memory.
const POINTERS: u32 = 0x400;
const PAGES: u32 = 0xC00;
const ELSEWHERE: u32 = 0x1000;
const MEMORY: u32 = 0x2000;

pub struct Random(u64);

impl Random {
    pub fn new(seed: u32) -> Self {
        let mut r = Self((seed as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        for _ in 0..4 {
            r.next();
        }
        r
    }

    pub fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }

    pub fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }

    /// Numbers where something is likely to happen.
    pub fn number(&mut self) -> u32 {
        const EDGES: [u32; 14] = [0, 1, 2, 0x7F, 0x80, 0xFF, 0x7FFF, 0x8000, 0xFFFF, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF, 0xFFFF_FF80, 0xFFFF_8000];
        match self.below(8) {
            0..=2 => self.next(),
            3 => EDGES[self.below(14) as usize],
            4 => self.next() & 0xFFFF,
            5 => self.next() << 16 | EDGES[self.below(14) as usize] & 0xFFFF,
            _ => self.below(96).wrapping_sub(32),
        }
    }

    pub fn float(&mut self) -> Float {
        let sign = self.below(2) != 0;
        let man = match self.below(6) {
            0 => 1 << 63,
            1 => !0,
            2 => (self.next() as u64) << 32,
            3 => !0 << self.below(64),
            _ => (self.next() as u64) << 32 | self.next() as u64,
        } | 1 << 63;
        let exp = match self.below(16) {
            0 => return Float::zero(sign),
            1 => return Float::infinity(sign),
            2 => 0x7FFF,
            3 => self.next() as u16 & 0x7FFF,
            4 => 0x3F81 - 30 + self.below(60) as u16,
            5 => 0x407E - 5 + self.below(10) as u16,
            6 => 0x3C01 - 60 + self.below(120) as u16,
            7 => 0x43FE - 5 + self.below(10) as u16,
            8 => self.below(70) as u16,
            9 => 0x7FFE - self.below(5) as u16,
            _ => 0x3FFF - 8 + self.below(48) as u16,
        };
        Float { sign, exp: exp.min(0x7FFF), man }
    }
}

/// The memory of one case: as it is in the image, but whatever else it touches is an error.
#[derive(Clone)]
pub struct Fence {
    slot: u32,
    /// Where the tables and pages for the MMU are.
    extra: u32,
    /// The program has no business on the stack of the exceptions: what others have left there is different in each run.
    is_user: bool,
    /// Something else was touched.
    strayed: bool,
}

/// Of the fence's memory: the first 32 KB as they are, then the slot.
const HERE: u32 = 0x8000;

impl Bus for Fence {
    fn map(&self, page: u32) -> Map {
        match page {
            2 if self.is_user => Map::Bus,
            0..=3 => Map::Ram(page << 12),
            _ if page == self.slot >> 12 => Map::Ram(HERE),
            _ if (self.extra..self.extra + EXTRA).contains(&(page << 12)) && page < 1 << 19 => Map::Ram((page << 12) - self.extra + HERE + SLOT),
            _ => Map::Bus,
        }
    }

    fn read(&mut self, mem: &mut [u8], at: u32, size: u8, _: &mut u64) -> Option<u32> {
        self.strayed |= at & !0xFFF != READ;
        (at & !0xFFF == READ).then(|| (0..1 << size).fold(0, |v, i| v << 8 | mem[at as usize + i] as u32))
    }

    fn write(&mut self, mem: &mut [u8], at: u32, size: u8, value: u32, _: &mut u64) -> Option<()> {
        if at >> 12 == 2 {
            let bytes = value.to_be_bytes();
            mem[at as usize..][..1 << size].copy_from_slice(&bytes[4 - (1 << size)..]);
            return Some(());
        }
        self.strayed |= at & !0xFFF != WRITE;
        (at & !0xFFF == WRITE).then_some(())
    }

    fn after(&mut self) -> After {
        After::default()
    }
}

/// All of the image is memory.
pub struct Flat;

impl Bus for Flat {
    fn map(&self, page: u32) -> Map {
        if (page as usize) < BYTES >> 12 { Map::Ram(page << 12) } else { Map::Bus }
    }

    fn read(&mut self, _: &mut [u8], _: u32, _: u8, _: &mut u64) -> Option<u32> {
        None
    }

    fn write(&mut self, _: &mut [u8], _: u32, _: u8, _: u32, _: &mut u64) -> Option<()> {
        None
    }

    fn after(&mut self) -> After {
        After::default()
    }
}

pub fn long(mem: &[u8], at: u32) -> u32 {
    u32::from_be_bytes(mem[at as usize..][..4].try_into().unwrap())
}

pub fn set_long(mem: &mut [u8], at: u32, v: u32) {
    mem[at as usize..][..4].copy_from_slice(&v.to_be_bytes());
}

pub fn set_word(mem: &mut [u8], at: u32, v: u16) {
    mem[at as usize..][..2].copy_from_slice(&v.to_be_bytes());
}

/// What all cases have in common: vectors, the program that runs them, something to be read. `first` page only, 32 KB.
fn low() -> Vec<u8> {
    let mut mem = vec![0; HERE as usize];
    let w = |at: u32| at as u16;
    let within = |at: u32| at as u16;
    let mut code: Vec<u16> = vec![
        // The next case, unless it was the last one.
        0x4FF8, w(STACK), // lea STACK,a7
        0x2078, w(CURRENT), // movea.l CURRENT,a0
        0xB1F8, w(END), // cmpa.l END,a0
        0x6400, 0, // bcc.w done
        0x4CE8, 0x001F, within(IN + SYSTEM), // movem.l (a0),d0-d4
        0x4E7B, 0x0807, // movec d0,srp
        0x4E7B, 0x1806, // movec d1,urp
        0xF518, // pflusha
        0x4E7B, 0x2003, // movec d2,tc
        0x4E7B, 0x3000, // movec d3,sfc
        0x4E7B, 0x4001, // movec d4,dfc
        0xF378, w(EMPTY), // frestore EMPTY
        0xF228, 0xD0FF, within(IN + NUMBERS), // fmovem.x (a0),fp0-fp7
        0xF228, 0x9000, within(IN + CONTROL), // fmove.l (a0),fpcr
        0xF228, 0x8800, within(IN + CONTROL + 4), // fmove.l (a0),fpsr
        0x2268, within(IN + USP), // movea.l (a0),a1
        0x4E61, // move.l a1,usp
        0x3F3C, 0, // move.w #0,-(a7)
        0x2F28, within(IN + REST), // move.l (a0),-(a7)
        0x3F28, within(IN + REST + 4), // move.w (a0),-(a7)
        0x4CE8, 0x7FFF, within(IN), // movem.l (a0),d0-a6
        0x4E73, // rte
    ];
    let handler = RUNNER + 2 * code.len() as u32;
    code.extend([
        0xF338, w(FRAME), // fsave FRAME
        0x21C8, w(KEPT), // move.l a0,KEPT
        0x2078, w(CURRENT), // movea.l CURRENT,a0
        0x48E8, 0x7EFF, within(OUT), // movem.l d0-d7/a1-a6,(a0)
        0x2178, w(KEPT), within(OUT + 56), // move.l KEPT,(a0)
        0x214F, within(OUT + 60), // move.l a7,(a0)
        0x4E69, // move.l usp,a1
        0x2149, within(OUT + USP), // move.l a1,(a0)
        0xF228, 0xF0FF, within(OUT + NUMBERS), // fmovem.x fp0-fp7,(a0)
        0xF228, 0xB000, within(OUT + CONTROL), // fmove.l fpcr,(a0)
        0xF228, 0xA800, within(OUT + CONTROL + 4), // fmove.l fpsr,(a0)
        0x4E7A, 0x0805, // movec mmusr,d0
        0x2140, within(OUT + STATUS), // move.l d0,(a0)
        0x4CD7, 0x7EFF, // movem.l (a7),d0-d7/a1-a6
        0x48E8, 0x7EFF, within(OUT + REST), // movem.l d0-d7/a1-a6,(a0)
        0x06B8, 0, SLOT as u16, w(CURRENT), // addi.l #SLOT,CURRENT
        0x4EF8, w(RUNNER), // jmp RUNNER
    ]);
    let done = RUNNER + 2 * code.len() as u32;
    code.extend([0x21FC, (MAGIC >> 16) as u16, MAGIC as u16, w(DONE), 0x4E72, 0x2700, 0x60FA]);
    // Addresses below VIRTUAL are what they are, for everybody.
    let start = done + 14;
    code.extend([0x203C, 0x007F, 0xC000, 0x4E7B, 0x0004, 0x4E7B, 0x0006, 0x4EF8, w(RUNNER)]); // move.l #,d0; movec d0,itt0; movec d0,dtt0; jmp
    assert!(RUNNER + 2 * code.len() as u32 <= CURRENT);
    code[7] = (done - (RUNNER + 14)) as u16;
    for (i, c) in code.into_iter().enumerate() {
        set_word(&mut mem, RUNNER + 2 * i as u32, c);
    }
    for vector in 0..256 {
        set_long(&mut mem, 4 * vector, handler);
    }
    set_long(&mut mem, 0, STACK);
    set_long(&mut mem, 4, start);
    set_long(&mut mem, CURRENT, SLOTS);
    let mut r = Random::new(0x1234);
    for at in (READ..WRITE).step_by(4) {
        let v = r.number();
        set_long(&mut mem, at, v);
    }
    mem
}

/// What the cases are about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Any instruction, in the order of their numbers.
    Any,
    /// The same for the supervisor.
    Supervisor,
    /// Several of them, the flags of one for the next.
    Many,
    /// Calculations of the FPU.
    Float,
    /// Its other instructions.
    FloatRest,
    /// Memory behind tables: some of it isn't there, or not for everybody.
    Mmu,
}

pub struct Case {
    pub slot: u32,
    /// The memory of the slot, ready to run.
    pub page: Vec<u8>,
    /// Tables and pages for the MMU, and where they are.
    pub extra: Vec<u8>,
    pub extra_at: u32,
    /// Where each instruction is.
    pub at: Vec<u32>,
}

pub struct Maker {
    low: Vec<u8>,
}

impl Maker {
    pub fn new() -> Self {
        Self { low: low() }
    }

    /// The memory for these cases, with their numbers in order.
    pub fn image<'a>(&self, cases: impl IntoIterator<Item = &'a Case>) -> Vec<u8> {
        let mut mem = vec![0; BYTES];
        mem[..HERE as usize].copy_from_slice(&self.low);
        let mut count = 0;
        for c in cases {
            mem[c.slot as usize..][..SLOT as usize].copy_from_slice(&c.page);
            mem[c.extra_at as usize..][..c.extra.len()].copy_from_slice(&c.extra);
            count += 1;
        }
        set_long(&mut mem, END, SLOTS + count * SLOT);
        mem
    }

    /// The case with this number at the n-th place, if there is one: not all numbers lead to something harmless.
    pub fn case(&self, kind: Kind, seed: u32, n: usize) -> Option<Case> {
        let mut r = Random::new(seed);
        let slot = SLOTS + n as u32 * SLOT;
        let mut page = vec![0; SLOT as usize];
        let floats = matches!(kind, Kind::Float | Kind::FloatRest);
        // Data: numbers, addresses of other data, numbers for the FPU.
        let mut at = DATA;
        while at < DATA_END {
            match r.below(4) {
                0 => set_long(&mut page, at, slot + DATA + 0x100 + r.below(0x600)),
                1 if floats && at + 12 <= DATA_END => {
                    let f = r.float();
                    match r.below(3) {
                        0 => set_long(&mut page, at, f.to_single()),
                        1 => {
                            let d = f.to_double();
                            set_long(&mut page, at, (d >> 32) as u32);
                            set_long(&mut page, at + 4, d as u32);
                            at += 4;
                        }
                        _ => {
                            for (i, w) in f.to_words().into_iter().enumerate() {
                                set_long(&mut page, at + 4 * i as u32, w);
                            }
                            at += 8;
                        }
                    }
                }
                _ => set_long(&mut page, at, r.number()),
            }
            at += 4;
        }
        let digits = matches!(kind, Kind::Any | Kind::Supervisor) && is_decimal(seed as u16);
        // Decimal numbers have to be some: what comes of other digits nobody knows.
        let decent = |v: u32| (0..8).fold(0, |n, i| n | ((v >> (4 * i) & 15) % 10) << (4 * i));
        if digits {
            for at in (DATA..DATA_END).step_by(4) {
                let v = decent(long(&page, at));
                set_long(&mut page, at, v);
            }
        }
        let extra_at = EXTRAS + n as u32 * EXTRA;
        let mut extra = Vec::new();
        if kind == Kind::Mmu {
            extra = tables(&mut r, extra_at, &mut page);
        }
        let near = |r: &mut Random| if kind == Kind::Mmu && r.below(5) != 0 { behind(r) } else { slot + DATA + 0x200 + r.below(0x400) };
        let mut regs = [0; 17];
        for (i, v) in regs.iter_mut().enumerate() {
            *v = if i < 8 {
                if digits { decent(r.number()) } else { r.number() }
            } else if r.below(4) != 0 {
                near(&mut r) & !3
            } else {
                near(&mut r)
            };
        }
        regs[16] &= !1;
        for (i, v) in regs.iter().enumerate() {
            set_long(&mut page, IN + 4 * i as u32, *v);
        }
        for i in 0..8 {
            let f = if floats { r.float() } else { Float::from_int(i as i32 - 3) };
            for (j, w) in f.to_words().into_iter().enumerate() {
                set_long(&mut page, IN + NUMBERS + 12 * i + 4 * j as u32, w);
            }
        }
        if floats {
            let mode = r.below(3) << 6 | r.below(4) << 4;
            set_long(&mut page, IN + CONTROL, mode);
            let codes = r.next() & 0x0FFF_00F8;
            set_long(&mut page, IN + CONTROL + 4, codes);
        }
        let system = if kind == Kind::Supervisor || kind == Kind::Mmu && r.below(2) == 0 { 0x2700 } else { 0 };
        let sr = system | r.below(32) as u16;
        set_long(&mut page, IN + REST, slot + CODE);
        set_word(&mut page, IN + REST + 4, sr);
        // Until it is known where they end.
        for at in (CODE..DATA).step_by(2) {
            set_word(&mut page, at, 0x4E4F);
        }

        let mut mem = self.low.clone();
        mem.extend(&page);
        mem.extend(&extra);
        let mut cpu = Cpu::new(Fence { slot, extra: if extra.is_empty() { 0 } else { extra_at }, is_user: !matches!(kind, Kind::Supervisor | Kind::Mmu), strayed: false }, mem);
        cpu.reset();
        if kind == Kind::Mmu {
            // The program before the cases does it; here a few instructions of its kind.
            cpu.set_a(0, slot);
            cpu.set_a(7, STACK);
            let head = long(&self.low, 4);
            cpu.set_pc(head);
            while cpu.pc() != RUNNER {
                cpu.step();
            }
            cpu.set_a(0, slot);
            cpu.set_pc(RUNNER + 16);
            for _ in 0..7 {
                cpu.step();
            }
        }
        cpu.fpu.whole = true;
        cpu.set_a(7, STACK);
        for (i, f) in cpu.fpu.r.iter_mut().enumerate() {
            let at = IN + NUMBERS + 12 * i as u32;
            *f = Float::from_words([long(&page, at), long(&page, at + 4), long(&page, at + 8)]);
        }
        cpu.fpu.fpcr = long(&page, IN + CONTROL);
        cpu.fpu.fpsr = long(&page, IN + CONTROL + 4);
        for i in 0..8 {
            cpu.set_d(i, regs[i]);
            cpu.set_a(i, if i == 7 { STACK } else { regs[8 + i] });
        }
        cpu.set_sr(sr);
        if system == 0 {
            cpu.set_a(7, regs[16]);
        }
        cpu.set_pc(slot + CODE);
        // The user's stack pointer for a supervisor.
        if system != 0 {
            set_long(&mut page, IN + USP, regs[16]);
        }

        let start = cpu.clone();
        let mut places = Vec::new();
        let several = matches!(kind, Kind::Many | Kind::Mmu);
        let count = match kind {
            Kind::Many => 12,
            Kind::Mmu => 6,
            _ => 1,
        };
        let mut is_last = false;
        for step in 0..count {
            let pc = cpu.pc();
            let first = if kind == Kind::Any || kind == Kind::Supervisor { seed as u16 } else { 0 };
            for _attempt in 0..if several { 20 } else { 1 } {
                let mut words = instruction(&mut r, kind, first, slot);
                if words[0] & 0xFF00 == 0x0800 {
                    // The number of a bit: the manual has only zeros above it, and QEMU insists on them.
                    words[1] &= 0xFF;
                }
                if words[0] & 0xFFF8 == 0xF620 {
                    words[1] |= 0x8000;
                }
                if words[0] & 0xFFC0 == 0xF200 && words[1] >> 14 == 3 {
                    // Lists of registers: the one for downwards only belongs to -(An).
                    let down = words[0] & 0x38 == 0x20 && words[1] & 0x2000 != 0;
                    words[1] = words[1] & !0x1000 | if down { 0 } else { 0x1000 };
                }
                if words[0] & 0xFFC0 == 0xF240 {
                    // There are 32 conditions.
                    words[1] &= 31;
                }
                if !is_allowed(kind, &words) {
                    continue;
                }
                let mut next = cpu.clone();
                for (i, w) in words.iter().enumerate() {
                    set_word(&mut next.mem, pc - slot + HERE + 2 * i as u32, *w);
                }
                next.remap();
                let before = next.mem.clone();
                next.step();
                let known = {
                    let mut was = cpu.clone();
                    was.mem.copy_from_slice(&before);
                    is_known(words[0], &was, &next, slot)
                };
                if self.is_fine(&next, &before, &page) && !known {
                    let after = next.pc();
                    let is_over = after < SLOTS;
                    // A jump into its own second word: it would be cut off there.
                    let far = matches!(words[0] & 0xF0F8, 0x50C8) || words[0] >> 12 == 6 && matches!(words[0] & 0xFF, 0 | 0xFF) || words[0] >> 12 == 15;
                    if far && after > pc && after < pc + 4 {
                        continue;
                    }
                    // As long as the instruction is, or at least what it was made of. CHK and others that trap tell the next one.
                    let next_one = if is_over { long(&next.mem, next.a(7) + 2) } else { after };
                    let len = if next_one > pc && next_one <= pc + 22 { (next_one - pc) / 2 } else { words.len() as u32 };
                    let end = pc + 2 * len;
                    // Behind the tables: only if it ends there at once, with the instruction that ends all cases or none at all.
                    let is_behind = after >= VIRTUAL && kind == Kind::Mmu && {
                        let mut on = next.clone();
                        on.step();
                        on.pc() < SLOTS && self.is_fine(&on, &before, &page) && (long(&on.mem, on.a(7) + 4) & 0xFFF == 0xBC || long(&on.mem, on.a(7) + 4) & 0xFFF == 8 && long(&on.mem, on.a(7) + 12) >> 16 & 3 == 2)
                    };
                    if !is_over && !is_behind && !(slot + CODE..slot + DATA - 24).contains(&after) || kind == Kind::Many && (is_over || after != end) {
                        continue;
                    }
                    if is_over {
                        // Of an instruction that failed: only what it needs. The other one also reads what comes after it.
                        let all = words.clone();
                        let with = |len: usize| {
                            let mut cpu = cpu.clone();
                            for (i, w) in all.iter().enumerate() {
                                set_word(&mut cpu.mem, pc - slot + HERE + 2 * i as u32, if i < len { *w } else { 0x4E4F });
                            }
                            cpu.remap();
                            cpu.step();
                            cpu
                        };
                        let frame = next.a(7) as usize..STACK as usize;
                        let same = |a: &Cpu<Fence>| a.pc() == next.pc() && a.sr() == next.sr() && (0..8).all(|i| a.d(i) == next.d(i) && a.a(i) == next.a(i)) && a.mem[frame.clone()] == next.mem[frame.clone()];
                        // MOVE16 without its second word is another matter.
                        let least = if words[0] & 0xFFF8 == 0xF620 { 2 } else { 1 };
                        if let Some(short) = (least..len as usize).find(|n| same(&with(*n))) {
                            words.truncate(short);
                            next = with(short);
                        }
                    }
                    let (len, end) = (len.min(words.len() as u32), pc + 2 * len.min(words.len() as u32));
                    let was = page.clone();
                    for (i, w) in words.iter().take(len as usize).enumerate() {
                        set_word(&mut page, pc - slot + 2 * i as u32, *w);
                    }
                    for i in len..words.len() as u32 {
                        set_word(&mut next.mem, pc - slot + HERE + 2 * i, 0x4E4F);
                    }
                    if !is_over && !is_behind {
                        set_word(&mut page, after - slot, 0x4E4F);
                    }
                    if end < slot + DATA {
                        set_word(&mut page, end - slot, 0x4E4F);
                    }
                    next.remap();
                    // Once more, as it will be: it may have read its own words.
                    let mut again = cpu.clone();
                    again.mem[(HERE + CODE) as usize..(HERE + DATA) as usize].copy_from_slice(&page[CODE as usize..DATA as usize]);
                    // The runner's own data are others there, and below the stack is what the cases before have left.
                    let top = if again.sr() & 0x2000 != 0 { again.a(7) } else { STACK } as usize;
                    again.mem[CURRENT as usize..top].fill(0x99);
                    again.step();
                    let same = |a: &Cpu<Fence>, b: &Cpu<Fence>| (0..8).all(|i| a.d(i) == b.d(i) && a.a(i) == b.a(i)) && a.fpu.r == b.fpu.r && a.fpu.fpsr == b.fpu.fpsr;
                    if again.pc() != after || again.sr() != next.sr() || !same(&again, &next) {
                        page = was;
                        break;
                    }
                    cpu = next;
                    places.push(pc);
                    // After a move from CCR, QEMU has older flags again if the next instructions don't set all of them.
                    is_last = words[0] & 0xFFC0 == 0x42C0 || is_over || is_behind;
                    break;
                }
            }
            if places.len() <= step || is_last {
                break;
            }
        }
        if several {
            // One of them may have read words that others came to later.
            let mut again = start;
            again.mem[(HERE + CODE) as usize..(HERE + DATA) as usize].copy_from_slice(&page[CODE as usize..DATA as usize]);
            for pc in &places {
                if again.pc() != *pc {
                    return None;
                }
                again.step();
            }
            let code = |mem: &[u8]| mem[(HERE + CODE) as usize..(HERE + DATA) as usize] == page[CODE as usize..DATA as usize];
            if !code(&again.mem) || again.pc() != cpu.pc() || (0..8).any(|i| again.d(i) != cpu.d(i) || again.a(i) != cpu.a(i)) {
                return None;
            }
        }
        (!places.is_empty()).then_some(Case { slot, page, at: places, extra_at: if extra.is_empty() { 0 } else { extra_at }, extra })
    }

    /// Whether it only changed what is its own.
    fn is_fine(&self, cpu: &Cpu<Fence>, before: &[u8], page: &[u8]) -> bool {
        if cpu.is_halted() || cpu.is_stopped() || cpu.bus.strayed {
            return false;
        }
        let top = STACK as usize - 64;
        if cpu.mem[..top] != self.low[..top] || cpu.mem[STACK as usize..HERE as usize] != self.low[STACK as usize..] {
            return false;
        }
        let here = &cpu.mem[HERE as usize..][..SLOT as usize];
        // Writing to its own code is another matter.
        if here[CODE as usize..DATA as usize] != before[(HERE + CODE) as usize..(HERE + DATA) as usize] {
            return false;
        }
        if here[IN as usize..] != page[IN as usize..] || here[..CODE as usize] != page[..CODE as usize] {
            return false;
        }
        let is_over = cpu.pc() < SLOTS;
        if !is_over {
            let top_of_all = STACK - 64..=STACK;
            return cpu.sr() & 0x2000 != 0 && top_of_all.contains(&cpu.a(7)) && cpu.a(7) & 1 == 0 || cpu.sr() & 0x2000 == 0 && cpu.mem[top..STACK as usize] == self.low[top..STACK as usize];
        }
        // An exception: any but one for a place that isn't there, and with the stack where it belongs.
        let frame = cpu.a(7);
        let vector = |frame: u32| long(&cpu.mem, frame + 4) & 0xFFFF;
        // An access that goes on in another page which isn't there: the manual wants the address of its first byte, QEMU has that of the page.
        if (STACK - 64..STACK).contains(&frame) && vector(frame) == 0x7008 && long(&cpu.mem, frame + 12) >> 27 & 1 != 0 {
            return false;
        }
        // With many a place that an instruction can't have, QEMU does something else than to refuse it, and hits other cases.
        (STACK - 64..STACK).contains(&frame) && cpu.pc() == long(&cpu.mem, 8) && (vector(frame) & 0xFFF != 8 || cpu.bus.extra != 0 && long(&cpu.mem, frame + 0x14) >= VIRTUAL) && vector(frame) != 0x10
    }
}

/// Tables with a bit of everything in them, for a few places of the supervisor and the user, and memory behind them.
fn tables(r: &mut Random, base: u32, page: &mut [u8]) -> Vec<u8> {
    let mut extra = vec![0; EXTRA as usize];
    let large = r.below(4) == 0;
    // The descriptor of a page: mostly there, sometimes in another place, only read, only for the supervisor, or used before.
    let page_of = |r: &mut Random, direct: bool| {
        let at = base + MEMORY + if large { r.below(3) << 13 } else { r.below(6) << 12 };
        let bits = r.next() & 0x7FF & if r.below(3) == 0 { 0x7FC } else { 0x778 };
        match r.below(12) {
            // Not in the other places: QEMU takes everything there for a page.
            0 if !direct => r.next() & !3,
            1 | 2 if !direct => (base + ELSEWHERE + 4 * r.below(32)) | 2,
            n => at | bits | if n & 1 != 0 { 1 } else { 3 },
        }
    };
    for i in 0..32 {
        let v = page_of(r, true);
        set_long(&mut extra, ELSEWHERE + 4 * i, v);
    }
    for i in 0..8 * 64 {
        if i % 64 < 6 || i % 64 > 61 || i % 32 > 30 {
            let v = page_of(r, false);
            set_long(&mut extra, PAGES + 4 * (i % 256), v);
        }
    }
    // One of the upper levels: 3 bits below the address are how it was used and that nobody may write.
    let table_of = |r: &mut Random, at: u32| match r.below(24) {
        0 => at & !3 | r.below(2),
        n => at | ((n < 3) as u32 * 4) | ((n & 1) * 8) | 2 | r.below(2),
    };
    for table in 0..4 {
        for i in [0, 1, 2, 126, 127] {
            let at = base + PAGES + r.below(4) * 0x100;
            let v = table_of(r, at);
            set_long(&mut extra, POINTERS + 0x200 * table + 4 * i, v);
        }
    }
    for root in 0..2 {
        for i in 64..67 {
            let at = base + POINTERS + r.below(4) * 0x200;
            let v = table_of(r, at);
            set_long(&mut extra, 0x200 * root + 4 * i, v);
        }
    }
    for at in (MEMORY..EXTRA).step_by(4) {
        // Mostly something to run into, so that a jump there comes to an end.
        let v = if r.below(3) == 0 { 0x4E4F_4E4F } else { r.number() };
        set_long(&mut extra, at, v);
    }
    for (i, v) in [base, base + 0x200, if large { 0xC000 } else { 0x8000 }, r.below(8), r.below(8)].into_iter().enumerate() {
        set_long(page, IN + SYSTEM + 4 * i as u32, v);
    }
    extra
}

/// An address that goes through those tables, often near the end of a page.
fn behind(r: &mut Random) -> u32 {
    let pointer = [0, 0, 1, 1, 2, 126, 127][r.below(7) as usize];
    let page = [0, 1, 2, 3, 4, 5, 62, 63][r.below(8) as usize];
    let offset = if r.below(3) == 0 { 0x1000 - r.below(20) } else { r.below(0x1000) };
    VIRTUAL + (r.below(3) << 25) + (pointer << 18) + (page << 12) + offset
}

/// Something that looks like an instruction with its further words.
fn instruction(r: &mut Random, kind: Kind, first: u16, slot: u32) -> Vec<u16> {
    let mut words = Vec::new();
    match kind {
        Kind::Any | Kind::Supervisor => {
            words.push(first);
            // Half of them have a word before those of the address, and the FPU's tell much with it.
            if r.below(2) == 0 || first >> 6 == 0xF200 >> 6 {
                words.push(if r.below(2) == 0 { r.next() as u16 } else { r.below(8) as u16 * 0x1111 });
            }
        }
        Kind::Many => {
            // Those that calculate more often than others.
            let line = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 14, 14, 0][r.below(16) as usize];
            words.push((line << 12 | r.below(0x1000)) as u16);
            if r.below(3) == 0 {
                words.push(r.next() as u16);
            }
        }
        Kind::Mmu => {
            let ea = [2, 2, 3, 4, 5][r.below(5) as usize] << 3 | r.below(7) as u16;
            let (n, size) = (r.below(8) as u16, r.below(3) as u16);
            let more = r.next() as u16;
            let move_size = [1, 3, 2][size as usize] << 12;
            let two = match r.below(24) {
                0..=3 => [move_size | n << 9 | ea, more],
                4..=7 => [move_size | n << 9 | [2, 3, 4][r.below(3) as usize] << 6 | r.below(8) as u16, more],
                8 | 9 => [move_size | (n % 7) << 9 | [2, 3, 4][r.below(3) as usize] << 6 | ea, more],
                10 | 11 => [0x0E00 | size << 6 | ea, more & 0xF800],
                12 => [[0x4880, 0x4C80][r.below(2) as usize] | (size & 1) << 6 | ea, more],
                13 => [0x08C0 | (size + 1) << 9 | ea, more & 0x01C7],
                14 => [0x4AC0 | ea, more],
                15 => [0x4600 | size << 6 | ea, more],
                16 => [[0xD100, 0x8100, 0x9100][r.below(3) as usize] | n << 9 | size << 6 | ea, more],
                17 => [0xE8C0 | n << 8 | ea, more & if n & 1 != 0 { 0x7FFF } else { 0x0FFF }],
                18 => [0xF620 | (n % 7), 0x8000 | more & 0x7000],
                19 | 20 => [0xF548 | (more & 1) << 5 | (n % 7), 0x4E71],
                21 => [0xF500 | (more & 3) << 3 | (n % 7), 0x4E71],
                22 => [[0x4ED0, 0x4E90][r.below(2) as usize] | (n % 7), 0x4E71],
                _ => [0x4850 | (n % 7), more],
            };
            words.extend(two);
        }
        Kind::Float => {
            let mut ea = r.below(64) as u16;
            let op = [0, 0x40, 0x44, 4, 0x41, 0x45, 0x18, 0x58, 0x5C, 0x1A, 0x5A, 0x5E, 0x20, 0x60, 0x64, 0x22, 0x62, 0x66, 0x23, 0x63, 0x67, 0x24, 0x27, 0x28, 0x68, 0x6C, 0x38, 0x3A][r.below(28) as usize];
            let ext = match r.below(8) {
                0..=2 => {
                    ea = 0;
                    op
                }
                3 => 0x6000,
                _ => 0x4000 | op,
            };
            words.extend([0xF200 | ea, ext | (r.below(64) as u16) << 7]);
        }
        Kind::FloatRest => {
            let ea = r.below(64) as u16;
            let two: [u16; 2] = match r.below(8) {
                0 => [0xF200 | ea, 0x8000 | (r.below(16) as u16) << 10],
                1 => [0xF200 | ea, 0xC000 | (r.next() as u16 & 0x38FF)],
                2..=4 => [0xF240 | ea, r.below(32) as u16],
                5 => [0xF280 | r.below(32) as u16, r.below(16) as u16 * 2],
                6 => [0xF200 | ea, r.next() as u16],
                _ => [0xF240 | r.below(256) as u16, r.next() as u16],
            };
            words.extend(two);
        }
    }
    while words.len() < 11 {
        match r.below(10) {
            0..=2 => {
                let to = slot + DATA + 0x100 + r.below(0x600);
                words.extend([(to >> 16) as u16, to as u16]);
            }
            3 | 4 => words.push(r.below(64).wrapping_sub(32) as u16),
            5 => words.push(r.next() as u16),
            // With an index: short, and with all that there is.
            6 => words.push((r.next() & 0xFE00 | r.below(64)) as u16),
            7 => words.push((r.next() & 0xFEF7 | 0x100) as u16),
            8 => words.push((READ + r.below(0x1000)) as u16),
            _ => words.push((WRITE + r.below(0x1000)) as u16),
        }
    }
    words.truncate(11);
    for w in words.iter_mut().skip(if first >> 12 == 15 { 2 } else { 1 }).filter(|w| **w & 0x100 != 0) {
        // If it is about an index: a bit that must be 0, and a way to add it that isn't one.
        *w &= if *w & 7 == 4 { !12 } else { !8 };
    }
    words
}

/// Leaves out what can't be compared this way.
fn is_allowed(kind: Kind, words: &[u16]) -> bool {
    let code = words[0];
    // CMP2 with a place that it can't have: QEMU 11 gives up altogether.
    if code & 0xF9C0 == 0x00C0 && code >> 9 != 3 && (matches!(code >> 3 & 7, 0 | 1 | 3 | 4) || code & 0x3F > 0x3B) {
        return false;
    }
    // CAS.B, TAS, ADDX.B, SUBX.B and CMPM.B with the stack pointer, which stays even after a byte. QEMU forgets that.
    let steps = matches!(code & 0xF1F8, 0x9108 | 0xD108 | 0xB108) && (code & 7 == 7 || code >> 9 & 7 == 7);
    if steps || matches!(code, 0x0ADF | 0x0AE7 | 0x4ADF | 0x4AE7) {
        return false;
    }
    // Shifts in memory by one: whether the sign stays QEMU takes from a bit that belongs to the place.
    if code & 0xFCC0 == 0xE0C0 && (code >> 3 ^ code >> 9) & 1 != 0 {
        return false;
    }
    // PACK, UNPK and FDBcc, which it doesn't have. CINV and CPUSH of nothing, which aren't instructions.
    if matches!(code & 0xF1F0, 0x8140 | 0x8180) || code & 0xFFF8 == 0xF248 || code & 0xFF38 == 0xF400 || code & 0xFF38 == 0xF420 {
        return false;
    }
    // LINK and UNLK with the stack pointer itself: the manual's steps, one after another, give something else than QEMU has.
    if matches!(code, 0x480F | 0x4E57 | 0x4E5F) {
        return false;
    }
    // Several of FPCR, FPSR and FPIAR: QEMU has them the other way round in memory, and doesn't always move the address
    // register.
    let control = code & 0xFFC0 == 0xF200 && words[1] >> 14 == 2;
    if control && (!matches!(words[1] >> 10 & 7, 2 | 4) || code & 0x38 == 0x20) {
        return false;
    }
    // BFFFO in a register: the manual adds the offset as it is, QEMU only its lower five bits.
    if code & 0xFFF8 == 0xEDC0 && words[1] & 0x800 != 0 {
        return false;
    }
    // ASL in memory: QEMU never has an overflow.
    if code & 0xFFC0 == 0xE1C0 {
        return false;
    }
    // Conditions of the FPU that aren't there.
    if code & 0xFFA0 == 0xF2A0 {
        return false;
    }
    // Both halves of a product into the same register: nobody says which one is left.
    if code & 0xFFC0 == 0x4C00 && words[1] & 0x400 != 0 && words[1] >> 12 & 7 == words[1] & 7 {
        return false;
    }
    // Sequences end with the first exception, and flags that mean nothing would go on. And after CAS2 and a TRAPcc that isn't taken QEMU
    // doesn't know some flags any more: with NOP instead it agrees.
    if kind == Kind::Many && (unknown_flags(code) != 0 || matches!(code & 0xF0FF, 0x50FA..=0x50FC) || matches!(code, 0x0CFC | 0x0EFC)) {
        return false;
    }
    if kind == Kind::Mmu {
        // MOVES of the address register that it counts with, or of the stack pointer: QEMU counts after the new value is in it.
        return code >> 8 != 0x0E || words[1] >> 12 != 8 | code & 7 && words[1] >> 12 != 15;
    }
    if kind == Kind::Supervisor {
        // Those that change what the program around it needs: MOVEC to a register, the MMU, STOP, RESET, a frame of its own, tracing.
        return !matches!(code, 0x4E7B | 0x4E70 | 0x4E72 | 0x4E73 | 0xF500..=0xF5FF | 0x46C0..=0x46FF | 0x007C | 0x027C | 0x0A7C | 0xF300..=0xF37F | 0x0E00..=0x0EBF);
    }
    true
}

/// Where QEMU does something else than the manual says, and the manual is right.
fn is_known(code: u16, before: &Cpu<Fence>, cpu: &Cpu<Fence>, slot: u32) -> bool {
    // The smallest number divided by -1 ends QEMU, with an exception of the PC.
    if code & 0xF1C0 == 0x81C0 && before.d((code >> 9) as usize) == 1 << 31 {
        return true;
    }
    let vector = if cpu.pc() < SLOTS && (STACK - 64..STACK).contains(&cpu.a(7)) { (long(&cpu.mem, cpu.a(7) + 4) & 0xFFF) >> 2 } else { 0 };
    // CHK that finds something, and a division by 0: the address register of (An)+ or -(An) stays as it was.
    let chk = matches!(vector, 5 | 6) && matches!(code >> 3 & 7, 3 | 4) && matches!(code >> 12, 4 | 8);
    // It goes to odd addresses as if nothing was wrong with them.
    // It has sines and the like, though the real one leaves them to software; and it gives up at places that a number can't have.
    // A byte with the stack pointer, again. Numbers without their highest digit, but with an exponent: it goes on with them as they are.
    // From the FPU to a byte or word: it stores a long word in a register, and knows no limits. A list of no registers moves -(An).
    if code & 0xFFC0 == 0xF200 {
        let ext = before.mem[(before.pc() - slot + HERE) as usize + 2..][..2].iter().fold(0, |v, b| v << 8 | *b as u16);
        let short = ext >> 13 == 3 && matches!(ext >> 10 & 7, 4 | 6);
        if ext >> 13 == 2 && has_unnormal(&mut before.clone(), slot) || ext >> 10 & 7 == 6 && ext >> 14 == 1 && matches!(code & 0x3F, 0x1F | 0x27) {
            return true;
        }
        let (op, fpcr, fpsr) = (ext & 0x7F, before.fpu.fpcr, cpu.fpu.fpsr);
        if ext & 0xA000 == 0 {
            // FMOVE isn't rounded there. A precision of a single or double only counts for the digits, not for how large or small a
            // result may be. FSGLDIV and FSGLMUL have the smallest exponent of an x87. FCMP with a NAN reports it as an error.
            let (rounds, out_of_range) = (op & 0x40 != 0 || fpcr & 0xC0 != 0, fpsr & 0x1800 != 0);
            if op == 0 && rounds || out_of_range && (rounds || matches!(op, 0x24 | 0x27)) || op == 0x38 && fpsr & 0x0100_0000 != 0 {
                return true;
            }
        }
        // Where a NAN goes that comes from a register, and which one of two if one of them reports itself; and an integer or a double that has
        // more digits than FPCR says is rounded before anything is calculated with it.
        let nan = before.fpu.r[(ext >> 7 & 7) as usize].is_nan();
        let source_nan = ext >> 13 == 0 && before.fpu.r[(ext >> 10 & 7) as usize].is_nan();
        let short_digits = matches!(op, 0x24 | 0x27) && ext >> 15 == 0;
        if short_digits && (nan || source_nan || ext >> 10 == 0x12) || matches!(op, 0 | 0x40 | 0x44) && source_nan || ext >> 13 == 2 && nan {
            return true;
        }
        // A NAN goes through FNEG and FABS as it is. The smallest exponent is another one for these two, as above.
        let result = cpu.fpu.r[(ext >> 7 & 7) as usize];
        if ext >> 15 == 0 && matches!(op & !0x44, 0x18 | 0x1A) && result.is_nan() || short_digits && result.exp < 2 {
            return true;
        }
        let empty = |n: u16| before.fpu.r[(n & 7) as usize].exp == 0;
        if short_digits && (empty(ext >> 7) || ext >> 13 == 0 && empty(ext >> 10)) {
            return true;
        }
        // Two equal numbers below 0: the manual has N as well as Z. A move or test of a NAN that reports itself doesn't there. And it takes
        // the smallest exponent for a denormal's even if all digits are there.
        let snan = fpsr & 0x4000 != 0;
        if ext >> 15 == 0 && (op == 0x38 && fpsr >> 26 & 3 == 3 || snan && matches!(op, 0 | 0x40 | 0x44 | 0x3A) || op != 0x3A && result.exp == 0 && result.man >> 63 != 0) {
            return true;
        }
        if ext >> 13 == 3 && nan && !matches!(ext >> 10 & 7, 1 | 5) || nan && source_nan || ext >> 13 == 2 && matches!(ext >> 10 & 7, 0 | 5) && fpcr & 0xC0 != 0 {
            return true;
        }
        // Just below the smallest normal number of a single or double, and rounded up to it: QEMU only looks afterwards whether it is too small.
        let from = before.fpu.r[(ext >> 7 & 7) as usize].exp;
        if ext >> 13 == 3 && (ext >> 10 & 7 == 1 && from == 0x3F80 || ext >> 10 & 7 == 5 && from == 0x3C00) {
            return true;
        }
        if short && (code & 0x38 == 0 || cpu.fpu.fpsr & 0x2000 != 0) || ext & 0xE800 == 0xE800 && before.d((ext >> 4) as usize) & 0xFF == 0 || ext & 0xE8FF == 0xE000 {
            return true;
        }
    }
    let missing = (vector == 11 || cpu.fpu.waiting().is_some()) && matches!(code, 0xF200..=0xF37F);
    chk || vector == 3 || missing
}

/// Whether the next instruction, of the FPU, has to do with such a number: the hardware says so in its state frame.
fn has_unnormal(cpu: &mut Cpu<Fence>, slot: u32) -> bool {
    cpu.fpu.whole = false;
    cpu.step();
    if cpu.fpu.waiting() != Some(55) || !(slot..slot + DATA).contains(&cpu.pc()) {
        return false;
    }
    let pc = cpu.pc() - slot + HERE;
    set_word(&mut cpu.mem, pc, 0xF338);
    set_word(&mut cpu.mem, pc + 2, FRAME as u16);
    cpu.remap();
    cpu.set_sr(0x2700);
    cpu.step();
    [FRAME + 0x4C, FRAME + 0x58].into_iter().any(|at| long(&cpu.mem, at) & 0x7FFF_0000 != 0 && long(&cpu.mem, at + 4) >> 31 == 0 && long(&cpu.mem, at) & 0x7FFF_0000 != 0x7FFF_0000)
}

/// ABCD, SBCD and NBCD.
fn is_decimal(code: u16) -> bool {
    code & 0xB1F0 == 0x8100 || code & 0xFFC0 == 0x4800 && code & 0x38 != 8
}

/// As many cases as fit, from this number on, and the number after them. Of those that go through all instructions only every fifth, so that
/// a few images have something of everything.
pub fn make(maker: &Maker, kind: Kind, first: u32) -> (Vec<(u32, Case)>, u32) {
    let most = if kind == Kind::Mmu { ((BYTES as u32 - EXTRAS) / EXTRA) as usize } else { PER_IMAGE };
    let step = if matches!(kind, Kind::Any | Kind::Supervisor) { 5 } else { 1 };
    let (mut found, mut seed) = (Vec::new(), first);
    while found.len() < most && seed < first + 0x40000 {
        if let Some(c) = maker.case(kind, seed, found.len()) {
            found.push((seed, c));
        }
        seed += step;
    }
    (found, seed)
}

/// The condition codes that an instruction leaves as it likes.
fn unknown_flags(code: u16) -> u16 {
    match code {
        // ABCD, SBCD, NBCD: N and V.
        _ if is_decimal(code) => 0b01010,
        // Divisions: N and Z, if there is no result.
        _ if code & 0xF0C0 == 0x80C0 || code & 0xFFC0 == 0x4C40 => 0b01110,
        // CHK: everything but N.
        _ if code & 0xF140 == 0x4100 => 0b01111,
        // CMP2 and CHK2: N and V.
        _ if code & 0xF9C0 == 0x00C0 && code >> 9 != 3 => 0b01010,
        _ => 0,
    }
}

/// Runs an image to its end.
pub fn run(mem: Vec<u8>) -> Vec<u8> {
    let mut cpu = Cpu::new(Flat, mem);
    // Each case runs once: so all of them are translated at once.
    #[cfg(all(target_arch = "aarch64", target_os = "linux"))]
    {
        cpu.translate_into(luneo_beam_m68040::Zone::of_linux(1 << 21));
        cpu.translate_after(1);
    }
    cpu.reset();
    cpu.fpu.whole = true;
    let mut last = 0;
    while !cpu.is_stopped() && !cpu.is_halted() && cpu.count < 100_000_000 {
        if std::env::var("SLOW").is_ok() {
            let now = long(&cpu.mem, CURRENT);
            assert!(now & 0xFFF == 0 && now <= SLOTS + 0x100_0000, "after {last:x} at {:x}", cpu.pc());
            last = now;
            cpu.step();
            continue;
        }
        let count = cpu.count;
        cpu.run(count + 10_000);
    }
    assert!(long(&cpu.mem, DONE) == MAGIC, "the program is stuck at {:x} with case {:x}", cpu.pc(), long(&cpu.mem, CURRENT));
    cpu.mem
}

/// How large the stack frame is that begins with these long words.
fn frame_bytes(second: u32) -> u32 {
    match second >> 12 & 15 {
        2 | 3 => 12,
        4 => 16,
        7 => 60,
        _ => 8,
    }
}

/// What became of a case, without what means nothing: names and values.
fn outcome(c: &Case, mem: &[u8]) -> Vec<(String, u32)> {
    let mut all = Vec::with_capacity(if c.extra.is_empty() { 600 } else { 9000 });
    let out = c.slot + OUT;
    let mut take = |name: String, at: u32, mask: u32| all.push((name, long(mem, at) & mask));
    let last = c.at.last().map_or(0, |at| long(&c.page, at - c.slot));
    let unknown = unknown_flags((last >> 16) as u16);
    // With a result, a division has all flags.
    let frame = [long(mem, out + REST), long(mem, out + REST + 4)];
    let is_division = matches!(last >> 28, 8 | 4) && unknown == 0b01110;
    let vector = frame[1] >> 2 & 0x3FF;
    let unknown = if is_division && vector != 5 { if frame[0] >> 17 & 1 != 0 { 0b01100 } else { 0 } } else { unknown };
    // QEMU already has the flags of an instruction whose result can't be written.
    let unknown = if frame[1] >> 12 & 15 == 7 { 31 } else { unknown };
    take("sr".into(), out + REST, 0xFFFF_0000 & !((unknown as u32) << 16));
    take("pc".into(), out + REST, 0xFFFF);
    take("frame".into(), out + REST + 4, !0);
    for i in 2..frame_bytes(frame[1]) / 4 {
        // QEMU has an address where no write is pending, and other codes for locked reads and those of 16 bytes.
        let is_access = frame[1] >> 12 & 15 == 7;
        let odd_one = matches!(last >> 22, 0x2B | 0x33 | 0x3B | 0x12B) || last >> 20 == 0xF62;
        if i < 14 && !(is_access && i == 6) && !(is_access && i == 3 && odd_one) {
            // It says that a long word was a byte.
            let mask = if is_access && i == 3 { !0x60_0000 } else { !0 };
            take(format!("frame[{i}]"), out + REST + 4 * i, mask);
        }
    }
    for i in 0..8 {
        take(format!("d{i}"), out + 4 * i, !0);
    }
    for i in 0..6 {
        take(format!("a{}", i + 1), out + 32 + 4 * i, !0);
    }
    take("a0".into(), out + 56, !0);
    take("ssp".into(), out + 60, !0);
    take("usp".into(), out + USP, !0);
    // QEMU also keeps bits of them that aren't there, and takes a move to memory for something that sets the condition codes.
    take("fpcr".into(), out + CONTROL, 0xFFF0);
    let is_out = last >> 22 == 0xF200 >> 6 && last >> 13 & 7 == 3;
    // Only the exceptions that add up are there, not those of one instruction; and nothing at all from a condition.
    let is_condition = last >> 24 == 0xF2 && last >> 22 & 3 != 0;
    // FSGLMUL and FSGLDIV are never exact there.
    let is_short = last >> 22 == 0xF200 >> 6 && last >> 15 & 1 == 0 && matches!(last & 0x7F, 0x24 | 0x27);
    let known = if is_out {
        0x00FF_00F8
    } else if is_short {
        0x0FFF_00F0
    } else if is_condition {
        0x0FFF_0078
    } else {
        0x0FFF_00F8
    };
    take("fpsr".into(), out + CONTROL + 4, known);
    // Not FPIAR: QEMU doesn't keep it.
    for i in 0..8 {
        let at = out + NUMBERS + 12 * i;
        // The highest digit of a NAN means nothing.
        let digits = if long(mem, at) >> 16 & 0x7FFF == 0x7FFF { !0 >> 1 } else { !0 };
        take(format!("fp{i}.exp"), at, !0);
        take(format!("fp{i}.high"), at + 4, digits);
        take(format!("fp{i}.low"), at + 8, !0);
    }
    for at in (CODE..DATA_END).step_by(4) {
        take(format!("memory+{at:x}"), c.slot + at, !0);
    }
    take("mmusr".into(), out + STATUS, !0);
    // The descriptor of a page that is in another place: QEMU puts it where the reference to it was, and doesn't write down in the
    // other place how it was used. A page that was read first is never one that was written, and a write that isn't allowed leaves no
    // trace at all. tests/tables.rs has all of that as the manual says.
    let failed = frame[1] >> 12 & 15 == 7;
    for at in (0..c.extra.len() as u32).step_by(4) {
        let is_page = (PAGES..ELSEWHERE).contains(&at);
        let mask = match at {
            ELSEWHERE..MEMORY => 0,
            MEMORY.. => !0,
            _ if is_page && long(&c.extra, at) & 3 == 2 => 0,
            _ => !((is_page as u32 * 0x10) | (failed as u32 * 8)),
        };
        take(format!("extra+{at:x}"), c.extra_at + at, mask);
    }
    all
}

/// What is different between two runs of a case, without what means nothing. A fault of a bit field: which of its bytes is told isn't in the
/// manual, and QEMU may have written the first ones. And now and then QEMU says of a plain write that it
/// was a read, or of MOVES for the user that it was one for the supervisor.
pub fn compare(c: &Case, ours: &[u8], theirs: &[u8]) -> Vec<String> {
    let last = c.at.last().map_or(0, |at| long(&c.page, at - c.slot) >> 16);
    let is_moves = last >> 8 == 0x0E;
    let is_field = last & 0xF8C0 == 0xE8C0;
    let fails = |name: &str| is_field && (matches!(name, "frame[2]" | "frame[3]" | "frame[5]") || name.starts_with("extra")) && long(ours, c.slot + OUT + REST + 4) >> 12 & 15 == 7;
    // CAS over the end of a page: the manual has the address of its first byte in the frame, QEMU that of the second page.
    let crosses = |name: &str, a: u32, b: u32| matches!(last & 0xFFC0, 0x0CC0 | 0x0EC0) && matches!(name, "frame[2]" | "frame[5]") && (a | 0xFFF).wrapping_add(1) == b && a & 0xFFF > 0xFFC;
    let differ = |((name, a), (other, b)): ((String, u32), (String, u32))| {
        let same = a == b || name == "frame[3]" && a >> 24 & 1 == 0 && a | 1 << 24 == b || is_moves && name == "frame[3]" && a ^ b == 4 << 16 || fails(&name) || crosses(&name, a, b);
        (name != other || !same).then(|| format!("{name} is {a:08x}, there {b:08x}"))
    };
    outcome(c, ours).into_iter().zip(outcome(c, theirs)).filter_map(differ).collect()
}

/// One number for all that became of a case, for the recorded ones.
pub fn sum(c: &Case, mem: &[u8]) -> u32 {
    outcome(c, mem).into_iter().fold(0x811C_9DC5, |h, (_, v)| (h ^ v).wrapping_mul(0x0100_0193).rotate_left(11))
}

/// The numbers and sums of an image: how many and the first number, then of each the distance to the one before (255 is more to come) and
/// the sum.
pub fn pack(cases: &[(u32, u32)]) -> Vec<u8> {
    let mut last = cases[0].0;
    let mut bytes = [(cases.len() as u32).to_le_bytes(), last.to_le_bytes()].concat();
    for (seed, sum) in cases {
        let more = (seed - last) as usize;
        bytes.extend(vec![255; more / 255]);
        bytes.push((more % 255) as u8);
        bytes.extend(sum.to_le_bytes());
        last = *seed;
    }
    bytes
}

/// The images that were packed one after the other.
pub fn unpack(bytes: &[u8]) -> Vec<Vec<(u32, u32)>> {
    let mut rest = bytes.iter().copied();
    let mut images = Vec::new();
    while rest.len() > 0 {
        let mut long = || u32::from_le_bytes(std::array::from_fn(|_| rest.next().unwrap()));
        let (count, mut seed) = (long(), long());
        images.push(Vec::new());
        for _ in 0..count {
            loop {
                let more = rest.next().unwrap();
                seed += more as u32;
                if more < 255 {
                    break;
                }
            }
            images.last_mut().unwrap().push((seed, u32::from_le_bytes(std::array::from_fn(|_| rest.next().unwrap()))));
        }
    }
    images
}

/// What a case is, for a person.
pub fn show(c: &Case) -> String {
    let word = |at: u32| u16::from_be_bytes(c.page[at as usize..][..2].try_into().unwrap());
    let mut text = String::new();
    for at in (CODE..CODE + 0x80).step_by(2) {
        if word(at) != 0x4E4F {
            text += &format!("{:04x} ", word(at));
        }
    }
    text += &format!("\n    sr {:04x} fpcr {:x} fpsr {:x}, usp {:x}\n   ", word(IN + REST + 4), long(&c.page, IN + CONTROL), long(&c.page, IN + CONTROL + 4), long(&c.page, IN + USP));
    for i in 0..15 {
        text += &format!(" {}{} {:x}", if i < 8 { 'd' } else { 'a' }, i & 7, long(&c.page, IN + 4 * i));
    }
    if word(CODE) >> 12 == 15 {
        text += "\n   ";
        for i in 0..8 {
            let at = IN + NUMBERS + 12 * i;
            text += &format!(" fp{i} {:x}:{:08x}{:08x}", long(&c.page, at) >> 16, long(&c.page, at + 4), long(&c.page, at + 8));
        }
    }
    text
}

/// Runs an image and tells what every instruction in the slots has done.
pub fn steps(mem: Vec<u8>) {
    let mut cpu = Cpu::new(Flat, mem);
    cpu.reset();
    cpu.fpu.whole = true;
    let registers = |cpu: &Cpu<Flat>| (0..16).map(|i| if i < 8 { cpu.d(i) } else { cpu.a(i - 8) }).collect::<Vec<_>>();
    while !cpu.is_stopped() && !cpu.is_halted() {
        let (pc, before) = (cpu.pc(), registers(&cpu));
        cpu.step();
        if pc >= SLOTS {
            let words: Vec<_> = (0..3).map(|i| format!("{:08x}", long(&cpu.mem, pc + 4 * i))).collect();
            let changed: Vec<_> = registers(&cpu).iter().zip(before).enumerate().filter(|(_, (a, b))| *a != b).map(|(i, (a, _))| format!("{}{} {a:x}", if i < 8 { 'd' } else { 'a' }, i & 7)).collect();
            println!("{pc:x}: {} sr {:04x} {}", words.join(""), cpu.sr(), changed.join(" "));
        }
    }
}
