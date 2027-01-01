//! The 68000. Every access to the bus and every pause comes in its order and with its length, as the chips of the machine take the
//! bus from it in between. Checked against the vectors that `scripts/m68000-tests.sh` fetches.

use crate::state::kept;

/// What the processor is connected to. It has no clock of its own: an access takes four clocks and whatever the bus lets it wait.
pub trait Bus {
    /// A word, `at` is even. For a byte, too: the processor picks its half.
    fn read(&mut self, at: u32) -> u16;
    /// `lanes`: which bits are written; a byte is on both halves of `value`.
    fn write(&mut self, at: u32, value: u16, lanes: u16);
    /// The bus isn't used for so many clocks.
    fn idle(&mut self, clocks: u32);
    /// The level at the interrupt pins now, 0 to 7.
    fn level(&mut self) -> u8;
    /// The number of the exception for an interrupt of this level. Asking takes the bus four clocks or more.
    fn acknowledge(&mut self, level: u8) -> u8;
    /// The second half of TAS, for which the bus wasn't free since the first: a machine whose bus knows nothing of that may lose it.
    #[inline(always)]
    fn write_locked(&mut self, at: u32, value: u16, lanes: u16) {
        self.write(at, value, lanes);
    }
    /// The RESET instruction.
    fn reset(&mut self) {}
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub x: bool,
    pub n: bool,
    pub z: bool,
    pub v: bool,
    pub c: bool,
}

/// All that it holds between two instructions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cpu {
    pub d: [u32; 8],
    /// The last one is the stack pointer in use.
    pub a: [u32; 8],
    /// The stack pointer of the other mode.
    pub other_sp: u32,
    /// Of the next word to be fetched: four behind the instruction in `ird`.
    pub pc: u32,
    /// The instruction to be done next, and the word after it.
    pub ird: u16,
    pub irc: u16,
    pub flags: Flags,
    pub trace: bool,
    pub supervisor: bool,
    /// Interrupts up to this level wait.
    pub mask: u8,
    /// The level when it last looked.
    pub level: u8,
    /// Level 7 only counts when it is new.
    pub level_before: u8,
    /// STOP: only an interrupt goes on.
    pub stopped: bool,
    /// An error while it dealt with an error: only a reset helps.
    pub halted: bool,
    bad: Bad,
    /// The program counter an address error tells of now. It isn't exactly where the instruction is.
    report: u32,
}

/// An access to an odd address.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Bad {
    at: u32,
    write: bool,
    code: bool,
}

/// The instruction ends here with an exception.
enum Fault {
    /// For an address error; `bad` says why.
    Address,
    /// The instruction was refused, its exception has begun.
    Refused,
}
type Done<T = ()> = Result<T, Fault>;

/// Sizes as powers of two.
const B: u32 = 0;
const W: u32 = 1;
const L: u32 = 2;

const fn mask(size: u32) -> u32 {
    match size {
        B => 0xFF,
        W => 0xFFFF,
        _ => 0xFFFF_FFFF,
    }
}

const fn top(size: u32) -> u32 {
    match size {
        B => 0x80,
        W => 0x8000,
        _ => 0x8000_0000,
    }
}

const fn sign(value: u32, size: u32) -> u32 {
    match size {
        B => value as i8 as u32,
        W => value as i16 as u32,
        _ => value,
    }
}

/// Where an operand is.
#[derive(Clone, Copy)]
enum Place {
    D(usize),
    A(usize),
    /// `true`: relative to the program counter.
    M(u32, bool),
    Value(u32),
}

/// Sets of addressing modes, one bit each: Dn, An, (An), (An)+, -(An), d(An), d(An,Xn), abs.w, abs.l, d(PC), d(PC,Xn), #.
const ALL: u16 = 0xFFF;
const DATA: u16 = 0xFFD;
const CHANGE: u16 = 0x1FF;
const DATA_CHANGE: u16 = 0x1FD;
const MEMORY_CHANGE: u16 = 0x1FC;
const CONTROL: u16 = 0x7E4;
const CONTROL_CHANGE: u16 = 0x1E4;

const fn is_in(modes: u16, op: u16) -> bool {
    let (mode, r) = (op >> 3 & 7, op & 7);
    modes >> (if mode < 7 { mode } else { 7 + r }) & 1 != 0
}

const ADDRESS_ERROR: u32 = 3;
const ILLEGAL: u32 = 4;
const DIVIDED_BY_ZERO: u32 = 5;
const CHK: u32 = 6;
const TRAPV: u32 = 7;
const PRIVILEGE: u32 = 8;
const TRACE: u32 = 9;
const LINE_A: u32 = 10;
const LINE_F: u32 = 11;

impl Cpu {
    pub fn new() -> Self {
        Self::default()
    }

    /// Begins where the first two long words say.
    pub fn reset(&mut self, bus: &mut impl Bus) {
        *self = Self { d: self.d, a: self.a, other_sp: self.other_sp, supervisor: true, mask: 7, ..Self::default() };
        bus.idle(16);
        self.a[7] = (bus.read(0) as u32) << 16 | bus.read(2) as u32;
        let to = (bus.read(4) as u32) << 16 | bus.read(6) as u32;
        if self.go(bus, to).is_err() {
            self.halted = true;
        }
    }

    pub fn sr(&self) -> u16 {
        (self.trace as u16) << 15 | (self.supervisor as u16) << 13 | (self.mask as u16) << 8 | self.ccr()
    }

    fn ccr(&self) -> u16 {
        let f = self.flags;
        (f.x as u16) << 4 | (f.n as u16) << 3 | (f.z as u16) << 2 | (f.v as u16) << 1 | f.c as u16
    }

    pub fn set_sr(&mut self, sr: u16) {
        self.trace = sr & 0x8000 != 0;
        self.set_supervisor(sr & 0x2000 != 0);
        self.mask = (sr >> 8 & 7) as u8;
        self.set_ccr(sr);
    }

    fn set_ccr(&mut self, ccr: u16) {
        self.flags = Flags { x: ccr & 16 != 0, n: ccr & 8 != 0, z: ccr & 4 != 0, v: ccr & 2 != 0, c: ccr & 1 != 0 };
    }

    fn set_supervisor(&mut self, on: bool) {
        if self.supervisor != on {
            core::mem::swap(&mut self.a[7], &mut self.other_sp);
            self.supervisor = on;
        }
    }

    /// One instruction, or one exception, or a while of waiting.
    #[inline(always)]
    pub fn step(&mut self, bus: &mut impl Bus) {
        let special = self.level > self.mask || self.stopped || self.halted || (self.level == 7 && self.level_before != 7);
        if special && !self.waits(bus) {
            return;
        }
        self.level_before = self.level;
        let trace = self.trace;
        if self.instruction(bus) && trace && !self.halted {
            let pc = self.following();
            if self.exception(bus, TRACE, pc, 4).is_err() {
                self.address_error(bus);
            }
        }
    }

    /// The next instruction alone, without looking for interrupts or tracing. False: it wasn't executed (address error, illegal, privileged),
    /// so that it isn't traced either.
    #[inline(always)]
    pub fn instruction(&mut self, bus: &mut impl Bus) -> bool {
        match self.execute(bus, self.ird) {
            Ok(()) => return true,
            Err(Fault::Address) => self.address_error(bus),
            Err(Fault::Refused) => {}
        }
        false
    }

    /// Whether there is an instruction to be done now.
    #[cold]
    fn waits(&mut self, bus: &mut impl Bus) -> bool {
        if self.halted {
            bus.idle(4);
            return false;
        }
        if self.level > self.mask || (self.level == 7 && self.level_before != 7) {
            self.level_before = self.level;
            if self.interrupt(bus).is_err() {
                self.address_error(bus);
            }
            return false;
        }
        if self.stopped {
            self.level_before = self.level;
            self.look(bus);
            bus.idle(2);
        }
        !self.stopped
    }

    /// Where the next instruction is. Whoever asks goes somewhere else, and STOP is over.
    fn following(&mut self) -> u32 {
        if core::mem::take(&mut self.stopped) { self.pc } else { self.pc.wrapping_sub(4) }
    }

    fn interrupt(&mut self, bus: &mut impl Bus) -> Done {
        let (sr, level, pc) = (self.sr(), self.level, self.following());
        self.set_supervisor(true);
        self.trace = false;
        self.mask = level;
        bus.idle(6);
        self.a[7] = self.a[7].wrapping_sub(6);
        self.write(bus, self.a[7].wrapping_add(4), pc, W)?;
        let number = bus.acknowledge(level);
        bus.idle(4);
        self.write(bus, self.a[7], sr as u32, W)?;
        self.write(bus, self.a[7].wrapping_add(2), pc >> 16, W)?;
        self.vector(bus, number as u32)
    }

    /// `clocks`: before the first access.
    fn exception(&mut self, bus: &mut impl Bus, number: u32, pc: u32, clocks: u32) -> Done {
        let sr = self.sr();
        self.set_supervisor(true);
        self.trace = false;
        bus.idle(clocks);
        self.a[7] = self.a[7].wrapping_sub(6);
        self.write(bus, self.a[7].wrapping_add(4), pc, W)?;
        self.write(bus, self.a[7], sr as u32, W)?;
        self.write(bus, self.a[7].wrapping_add(2), pc >> 16, W)?;
        self.vector(bus, number)
    }

    fn vector(&mut self, bus: &mut impl Bus, number: u32) -> Done {
        let to = self.read(bus, 4 * number, L, false)?;
        self.jump(bus, to)?;
        bus.idle(2);
        self.next(bus)
    }

    #[cold]
    fn address_error(&mut self, bus: &mut impl Bus) {
        let (sr, bad, pc) = (self.sr(), self.bad, self.report);
        let space = (self.supervisor as u16) << 2 | if bad.code { 2 } else { 1 };
        let op = self.ird;
        let status = op & 0xFFE0 | (!bad.write as u16) << 4 | space;
        self.set_supervisor(true);
        self.trace = false;
        // The access that didn't happen takes its time, too.
        bus.idle(8);
        self.a[7] = self.a[7].wrapping_sub(14);
        let sp = self.a[7];
        let words = [(12, pc), (8, sr as u32), (10, pc >> 16), (6, op as u32), (4, bad.at), (0, status as u32), (2, bad.at >> 16)];
        for (at, value) in words {
            if self.write(bus, sp.wrapping_add(at), value, W).is_err() {
                self.halted = true;
                return;
            }
        }
        if self.vector(bus, ADDRESS_ERROR).is_err() {
            self.halted = true;
        }
    }

    #[inline(always)]
    fn even(&mut self, at: u32, write: bool, code: bool) -> Done {
        if at & 1 != 0 {
            self.bad = Bad { at, write, code };
            return Err(Fault::Address);
        }
        Ok(())
    }

    #[inline(always)]
    fn read(&mut self, bus: &mut impl Bus, at: u32, size: u32, code: bool) -> Done<u32> {
        if size == B {
            let word = bus.read(at & 0xFF_FFFE);
            return Ok((word >> (8 * (!at & 1)) & 0xFF) as u32);
        }
        self.even(at, false, code)?;
        let word = bus.read(at & 0xFF_FFFE) as u32;
        Ok(if size == W { word } else { word << 16 | bus.read(at.wrapping_add(2) & 0xFF_FFFE) as u32 })
    }

    /// The upper half first.
    #[inline(always)]
    fn write(&mut self, bus: &mut impl Bus, at: u32, value: u32, size: u32) -> Done {
        if size == B {
            bus.write(at & 0xFF_FFFE, value as u8 as u16 * 0x101, if at & 1 == 0 { 0xFF00 } else { 0x00FF });
            return Ok(());
        }
        self.even(at, true, false)?;
        if size == L {
            bus.write(at & 0xFF_FFFE, (value >> 16) as u16, 0xFFFF);
            bus.write(at.wrapping_add(2) & 0xFF_FFFE, value as u16, 0xFFFF);
        } else {
            bus.write(at & 0xFF_FFFE, value as u16, 0xFFFF);
        }
        Ok(())
    }

    /// It looks for interrupts before the last access.
    #[inline(always)]
    fn write_looking(&mut self, bus: &mut impl Bus, at: u32, value: u32, size: u32) -> Done {
        if size == L {
            self.write(bus, at, value >> 16, W)?;
            self.look(bus);
            return self.write(bus, at.wrapping_add(2), value, W);
        }
        self.look(bus);
        self.write(bus, at, value, size)
    }

    /// The lower half first.
    #[inline(always)]
    fn write_back(&mut self, bus: &mut impl Bus, at: u32, value: u32, size: u32) -> Done {
        if size == L {
            self.write(bus, at.wrapping_add(2), value, W)?;
            return self.write(bus, at, value >> 16, W);
        }
        self.write(bus, at, value, size)
    }

    #[inline(always)]
    fn fetch(&mut self, bus: &mut impl Bus) -> Done {
        self.even(self.pc, false, true)?;
        self.irc = bus.read(self.pc & 0xFF_FFFE);
        self.pc = self.pc.wrapping_add(2);
        Ok(())
    }

    /// The word after the instruction.
    #[inline(always)]
    fn word(&mut self, bus: &mut impl Bus) -> Done<u16> {
        let word = self.irc;
        self.fetch(bus)?;
        Ok(word)
    }

    /// The last fetch of an instruction. What it does after that, the next one can't see. Interrupts are looked for here.
    #[inline(always)]
    fn next(&mut self, bus: &mut impl Bus) -> Done {
        self.look(bus);
        self.last(bus)
    }

    /// Some instructions look for interrupts one access earlier: then `last` has the end without looking.
    #[inline(always)]
    fn look(&mut self, bus: &mut impl Bus) {
        self.level = bus.level();
    }

    #[inline(always)]
    fn last(&mut self, bus: &mut impl Bus) -> Done {
        self.ird = self.irc;
        self.fetch(bus)
    }

    /// Fetches the first word there; `next` has to follow.
    #[inline(always)]
    fn jump(&mut self, bus: &mut impl Bus, to: u32) -> Done {
        self.pc = to;
        self.fetch(bus)
    }

    fn go(&mut self, bus: &mut impl Bus, to: u32) -> Done {
        self.jump(bus, to)?;
        self.next(bus)
    }

    fn indexed(&mut self, bus: &mut impl Bus, base: u32) -> Done<u32> {
        let word = self.word(bus)?;
        let r = (word >> 12 & 7) as usize;
        let index = if word & 0x8000 != 0 { self.a[r] } else { self.d[r] };
        let index = if word & 0x800 != 0 { index } else { index as i16 as u32 };
        Ok(base.wrapping_add(index).wrapping_add(word as i8 as u32))
    }

    /// The operand that the lower six bits of the instruction name.
    #[inline(always)]
    fn place(&mut self, bus: &mut impl Bus, op: u16, size: u32) -> Done<Place> {
        let r = op as usize & 7;
        // The stack pointer stays even.
        let step = if size == B && r == 7 { 2 } else { 1 << size };
        self.report = self.pc.wrapping_sub(2);
        Ok(Place::M(
            match op >> 3 & 7 {
                0 => return Ok(Place::D(r)),
                1 => return Ok(Place::A(r)),
                2 => self.a[r],
                3 => {
                    let at = self.a[r];
                    if size == L {
                        // An odd address leaves the register as it was, only then.
                        self.even(at, false, false)?;
                    }
                    self.a[r] = at.wrapping_add(step);
                    at
                }
                4 => {
                    bus.idle(2);
                    if size != L {
                        self.report = self.pc;
                    }
                    self.a[r] = self.a[r].wrapping_sub(step);
                    self.a[r]
                }
                5 => self.a[r].wrapping_add(self.word(bus)? as i16 as u32),
                6 => {
                    bus.idle(2);
                    self.indexed(bus, self.a[r])?
                }
                _ => match r {
                    0 => {
                        self.report = self.pc;
                        self.word(bus)? as i16 as u32
                    }
                    1 => {
                        self.report = self.pc.wrapping_add(2);
                        (self.word(bus)? as u32) << 16 | self.word(bus)? as u32
                    }
                    2 => {
                        let pc = self.pc.wrapping_sub(2);
                        return Ok(Place::M(pc.wrapping_add(self.word(bus)? as i16 as u32), true));
                    }
                    3 => {
                        bus.idle(2);
                        let pc = self.pc.wrapping_sub(2);
                        return Ok(Place::M(self.indexed(bus, pc)?, true));
                    }
                    _ => return Ok(Place::Value(self.value(bus, size)?)),
                },
            },
            false,
        ))
    }

    #[inline(always)]
    fn value(&mut self, bus: &mut impl Bus, size: u32) -> Done<u32> {
        let first = self.word(bus)? as u32;
        Ok(if size == L { first << 16 | self.word(bus)? as u32 } else { first & mask(size) })
    }

    #[inline(always)]
    fn get(&mut self, bus: &mut impl Bus, place: Place, size: u32) -> Done<u32> {
        match place {
            Place::D(r) => Ok(self.d[r] & mask(size)),
            Place::A(r) => Ok(self.a[r] & mask(size)),
            Place::M(at, code) => self.read(bus, at, size, code),
            Place::Value(value) => Ok(value),
        }
    }

    #[inline(always)]
    fn operand(&mut self, bus: &mut impl Bus, op: u16, size: u32) -> Done<u32> {
        let place = self.place(bus, op, size)?;
        self.get(bus, place, size)
    }

    #[inline(always)]
    fn set_d(&mut self, r: usize, value: u32, size: u32) {
        self.d[r] = self.d[r] & !mask(size) | value & mask(size);
    }

    /// The result goes back to where the operand came from, after the next instruction was fetched.
    #[inline(always)]
    fn finish(&mut self, bus: &mut impl Bus, place: Place, value: u32, size: u32) -> Done {
        self.next(bus)?;
        match place {
            Place::D(r) => self.set_d(r, value, size),
            Place::M(at, _) => self.write_back(bus, at, value, size)?,
            _ => {}
        }
        Ok(())
    }

    #[inline(always)]
    fn logic(&mut self, value: u32, size: u32) -> u32 {
        self.flags = Flags { x: self.flags.x, n: value & top(size) != 0, z: value & mask(size) == 0, v: false, c: false };
        value & mask(size)
    }

    #[inline(always)]
    fn add(&mut self, a: u32, b: u32, size: u32) -> u32 {
        let sum = a.wrapping_add(b) & mask(size);
        let c = sum < b & mask(size);
        self.flags = Flags { x: c, n: sum & top(size) != 0, z: sum == 0, v: (a ^ sum) & (b ^ sum) & top(size) != 0, c };
        sum
    }

    /// `a` less `b`.
    #[inline(always)]
    fn sub(&mut self, a: u32, b: u32, size: u32) -> u32 {
        let (a, b) = (a & mask(size), b & mask(size));
        let rest = a.wrapping_sub(b) & mask(size);
        self.flags = Flags { x: b > a, n: rest & top(size) != 0, z: rest == 0, v: (a ^ b) & (a ^ rest) & top(size) != 0, c: b > a };
        rest
    }

    #[inline(always)]
    fn compare(&mut self, a: u32, b: u32, size: u32) {
        let x = self.flags.x;
        self.sub(a, b, size);
        self.flags.x = x;
    }

    /// With the bit that was left over, for long numbers: Z stays only as long as all is zero.
    fn add_x(&mut self, a: u32, b: u32, size: u32) -> u32 {
        let (a, b, zero) = (a & mask(size), b & mask(size), self.flags.z);
        let sum = a as u64 + b as u64 + self.flags.x as u64;
        let (c, sum) = (sum > mask(size) as u64, sum as u32 & mask(size));
        self.flags = Flags { x: c, n: sum & top(size) != 0, z: zero && sum == 0, v: (a ^ sum) & (b ^ sum) & top(size) != 0, c };
        sum
    }

    fn sub_x(&mut self, a: u32, b: u32, size: u32) -> u32 {
        let (a, b, zero) = (a & mask(size), b & mask(size), self.flags.z);
        let c = (a as u64) < b as u64 + self.flags.x as u64;
        let rest = a.wrapping_sub(b).wrapping_sub(self.flags.x as u32) & mask(size);
        self.flags = Flags { x: c, n: rest & top(size) != 0, z: zero && rest == 0, v: (a ^ b) & (a ^ rest) & top(size) != 0, c };
        rest
    }

    fn add_decimal(&mut self, a: u32, b: u32) -> u32 {
        let low = (a & 15) + (b & 15) + self.flags.x as u32;
        let plain = (a & 0xF0) + (b & 0xF0) + low;
        let mut sum = plain + if low > 9 { 6 } else { 0 };
        let c = sum & 0x3F0 > 0x90;
        if c {
            sum += 0x60;
        }
        self.flags = Flags { x: c, n: sum & 0x80 != 0, z: self.flags.z && sum & 0xFF == 0, v: !plain & sum & 0x80 != 0, c };
        sum & 0xFF
    }

    fn sub_decimal(&mut self, a: u32, b: u32) -> u32 {
        let x = self.flags.x as u32;
        let low = (a & 15).wrapping_sub(b & 15).wrapping_sub(x);
        let plain = (a & 0xF0).wrapping_sub(b & 0xF0).wrapping_add(low);
        let fix = if low & 0xF0 != 0 { 6 } else { 0 };
        let mut rest = plain.wrapping_sub(fix);
        if a.wrapping_sub(b).wrapping_sub(x) & 0x100 != 0 {
            rest = rest.wrapping_sub(0x60);
        }
        let c = a.wrapping_sub(b).wrapping_sub(fix).wrapping_sub(x) & 0x300 > 0xFF;
        self.flags = Flags { x: c, n: rest & 0x80 != 0, z: self.flags.z && rest & 0xFF == 0, v: plain & !rest & 0x80 != 0, c };
        rest & 0xFF
    }

    #[inline(always)]
    fn is(&self, condition: u16) -> bool {
        let f = self.flags;
        let is = match condition >> 1 & 7 {
            0 => true,
            1 => !f.c && !f.z,
            2 => !f.c,
            3 => !f.z,
            4 => !f.v,
            5 => !f.n,
            6 => f.n == f.v,
            _ => f.n == f.v && !f.z,
        };
        is != (condition & 1 != 0)
    }

    fn push(&mut self, bus: &mut impl Bus, value: u32) -> Done {
        self.a[7] = self.a[7].wrapping_sub(4);
        self.write(bus, self.a[7], value, L)
    }

    /// An instruction that there isn't, or that isn't allowed.
    #[cold]
    #[inline(never)]
    fn refuse(&mut self, bus: &mut impl Bus, number: u32) -> Done {
        let pc = self.pc.wrapping_sub(4);
        self.exception(bus, number, pc, 4)?;
        Err(Fault::Refused)
    }

    #[inline(always)]
    fn execute(&mut self, bus: &mut impl Bus, op: u16) -> Done {
        let (x, r, size) = ((op >> 9 & 7) as usize, op as usize & 7, op as u32 >> 6 & 3);
        self.report = self.pc.wrapping_sub(2);
        match op >> 12 {
            0 => self.line_0(bus, op),
            1 => self.move_(bus, op, B),
            2 => self.move_(bus, op, L),
            3 => self.move_(bus, op, W),
            4 => self.line_4(bus, op),
            5 if size == 3 && op >> 3 & 7 == 1 => self.count(bus, op),
            5 if size == 3 => {
                if !is_in(DATA_CHANGE, op) {
                    return self.refuse(bus, ILLEGAL);
                }
                let (place, is) = (self.place(bus, op, B)?, self.is(op >> 8));
                if let Place::D(_) = place {
                    self.finish(bus, place, if is { 0xFF } else { 0 }, B)?;
                    bus.idle(if is { 2 } else { 0 });
                    return Ok(());
                }
                self.get(bus, place, B)?;
                self.finish(bus, place, if is { 0xFF } else { 0 }, B)
            }
            5 => {
                if !is_in(if size == B { DATA_CHANGE } else { CHANGE }, op) {
                    return self.refuse(bus, ILLEGAL);
                }
                let (n, less) = (if x == 0 { 8 } else { x as u32 }, op & 0x100 != 0);
                let place = self.place(bus, op, size)?;
                if let Place::A(r) = place {
                    // All of it, whatever the size, and no flags.
                    self.next(bus)?;
                    bus.idle(4);
                    self.a[r] = if less { self.a[r].wrapping_sub(n) } else { self.a[r].wrapping_add(n) };
                    return Ok(());
                }
                let a = self.get(bus, place, size)?;
                let value = if less { self.sub(a, n, size) } else { self.add(a, n, size) };
                self.finish(bus, place, value, size)?;
                if size == L && matches!(place, Place::D(_)) {
                    bus.idle(4);
                }
                Ok(())
            }
            6 => {
                let (condition, base) = (op >> 8 & 15, self.pc.wrapping_sub(2));
                let to = base.wrapping_add(if op & 0xFF == 0 { self.irc as i16 as u32 } else { op as i8 as u32 });
                if condition == 1 {
                    bus.idle(2);
                    self.push(bus, if op & 0xFF == 0 { base.wrapping_add(2) } else { base })?;
                    self.report = to;
                    return self.go(bus, to);
                }
                if self.is(condition) {
                    bus.idle(2);
                    return self.go(bus, to);
                }
                bus.idle(4);
                if op & 0xFF == 0 {
                    self.fetch(bus)?;
                }
                self.next(bus)
            }
            7 => {
                if op & 0x100 != 0 {
                    return self.refuse(bus, ILLEGAL);
                }
                self.d[x] = self.logic(op as i8 as u32, L);
                self.next(bus)
            }
            0x8 if size == 3 => self.divide(bus, op),
            0xC if size == 3 => self.multiply(bus, op),
            0x8 | 0xC if op & 0x1F0 == 0x100 => {
                let sum = |cpu: &mut Self, a, b| if op & 0x4000 != 0 { cpu.add_decimal(a, b) } else { cpu.sub_decimal(a, b) };
                if op & 8 == 0 {
                    let value = sum(self, self.d[x] & 0xFF, self.d[r] & 0xFF);
                    self.set_d(x, value, B);
                    self.next(bus)?;
                    bus.idle(2);
                    return Ok(());
                }
                let (b, a) = self.two_below(bus, r, x, B)?;
                let value = sum(self, a, b);
                self.last(bus)?;
                self.write(bus, self.a[x], value, B)
            }
            0xC if matches!(op & 0x1F8, 0x140 | 0x148 | 0x188) => {
                match op & 0x1F8 {
                    0x140 => self.d.swap(x, r),
                    0x148 => self.a.swap(x, r),
                    _ => core::mem::swap(&mut self.d[x], &mut self.a[r]),
                }
                self.next(bus)?;
                bus.idle(2);
                Ok(())
            }
            0x9 | 0xB | 0xD if size == 3 => {
                let size = if op & 0x100 != 0 { L } else { W };
                if !is_in(ALL, op) {
                    return self.refuse(bus, ILLEGAL);
                }
                let place = self.place(bus, op, size)?;
                let b = sign(self.get(bus, place, size)?, size);
                self.next(bus)?;
                match op >> 12 {
                    0xB => self.compare(self.a[x], b, L),
                    0x9 => self.a[x] = self.a[x].wrapping_sub(b),
                    _ => self.a[x] = self.a[x].wrapping_add(b),
                }
                bus.idle(if op >> 12 == 0xB || size == L && matches!(place, Place::M(..)) { 2 } else { 4 });
                Ok(())
            }
            0x9 | 0xD if op & 0x130 == 0x100 => {
                let sum = |cpu: &mut Self, a, b| if op & 0x4000 != 0 { cpu.add_x(a, b, size) } else { cpu.sub_x(a, b, size) };
                if op & 8 == 0 {
                    let value = sum(self, self.d[x], self.d[r]);
                    self.set_d(x, value, size);
                    self.next(bus)?;
                    bus.idle(if size == L { 4 } else { 0 });
                    return Ok(());
                }
                let (b, a) = self.two_below(bus, r, x, size)?;
                let value = sum(self, a, b);
                if size == L {
                    self.look(bus);
                    self.write(bus, self.a[x].wrapping_add(2), value, W)?;
                    self.last(bus)?;
                    return self.write(bus, self.a[x], value >> 16, W);
                }
                self.last(bus)?;
                self.write(bus, self.a[x], value, size)
            }
            0xB if op & 0x138 == 0x108 => {
                self.report = self.pc;
                let step = |r| if size == B && r == 7 { 2 } else { 1 << size };
                let at = self.a[r];
                self.a[r] = at.wrapping_add(step(r).min(2));
                let b = self.read(bus, at, size, false)?;
                self.a[r] = at.wrapping_add(step(r));
                self.look(bus);
                let at = self.a[x];
                let a = self.read(bus, at, size, false)?;
                self.a[x] = at.wrapping_add(step(x));
                self.compare(a, b, size);
                self.last(bus)
            }
            0x8 | 0x9 | 0xB | 0xC | 0xD => {
                let up = op & 0x100 != 0;
                let line = op >> 12;
                let modes = match line {
                    0xB if up => DATA_CHANGE,
                    _ if up => MEMORY_CHANGE,
                    0x8 | 0xC => DATA,
                    _ if size == B => DATA,
                    _ => ALL,
                };
                if !is_in(modes, op) {
                    return self.refuse(bus, ILLEGAL);
                }
                let place = self.place(bus, op, size)?;
                let there = self.get(bus, place, size)?;
                let (a, b) = if up { (there, self.d[x]) } else { (self.d[x], there) };
                let value = match line {
                    0x8 => self.logic(a | b, size),
                    0x9 => self.sub(a, b, size),
                    0xB if up => self.logic(a ^ b, size),
                    0xB => {
                        self.compare(a, b, size);
                        self.next(bus)?;
                        bus.idle(if size == L { 2 } else { 0 });
                        return Ok(());
                    }
                    0xC => self.logic(a & b, size),
                    _ => self.add(a, b, size),
                };
                self.finish(bus, if up { place } else { Place::D(x) }, value, size)?;
                if size == L {
                    match place {
                        Place::M(..) => bus.idle(if up { 0 } else { 2 }),
                        _ => bus.idle(4),
                    }
                }
                Ok(())
            }
            0xE => self.shift(bus, op),
            0xA => self.refuse(bus, LINE_A),
            _ => self.refuse(bus, LINE_F),
        }
    }

    /// `-(Ay)` and `-(Ax)`: long words with their lower half first.
    fn two_below(&mut self, bus: &mut impl Bus, y: usize, x: usize, size: u32) -> Done<(u32, u32)> {
        bus.idle(2);
        self.report = self.pc;
        let mut both = [0; 2];
        for (value, r) in both.iter_mut().zip([y, x]) {
            if size == L {
                let low = self.read(bus, self.a[r].wrapping_sub(2), W, false)?;
                self.a[r] = self.a[r].wrapping_sub(4);
                *value = self.read(bus, self.a[r], W, false)? << 16 | low;
            } else {
                self.a[r] = self.a[r].wrapping_sub(if size == B && r == 7 { 2 } else { 1 << size });
                self.look(bus);
                *value = self.read(bus, self.a[r], size, false)?;
            }
        }
        Ok((both[0], both[1]))
    }

    /// DBcc.
    fn count(&mut self, bus: &mut impl Bus, op: u16) -> Done {
        let r = op as usize & 7;
        self.report = self.pc;
        let to = self.pc.wrapping_sub(2).wrapping_add(self.irc as i16 as u32);
        if self.is(op >> 8) {
            bus.idle(4);
            self.fetch(bus)?;
            return self.next(bus);
        }
        bus.idle(2);
        let n = (self.d[r] as u16).wrapping_sub(1);
        self.even(to, false, true)?;
        self.set_d(r, n as u32, W);
        if n != 0xFFFF {
            return self.go(bus, to);
        }
        // It has already looked there.
        bus.read(to & 0xFF_FFFE);
        self.fetch(bus)?;
        self.next(bus)
    }

    #[inline(always)]
    fn move_(&mut self, bus: &mut impl Bus, op: u16, size: u32) -> Done {
        let (mode, x) = (op >> 6 & 7, (op >> 9 & 7) as usize);
        if !is_in(if size == B { DATA } else { ALL }, op) || !is_in(if size == B { DATA_CHANGE } else { CHANGE }, mode << 3 | x as u16) {
            return self.refuse(bus, ILLEGAL);
        }
        let from = self.place(bus, op, size)?;
        let value = self.get(bus, from, size)?;
        if mode == 1 {
            self.a[x] = sign(value, size);
            return self.next(bus);
        }
        let before = self.flags;
        self.logic(value, size);
        let done = self.move_to(bus, op, size, from, value);
        if done.is_err() && size == L && self.bad.write {
            self.half_moved(op, value, from, before);
        }
        done
    }

    /// An address error at the end of a long move: it does the flags in two steps, and hasn't come to the end.
    #[cold]
    fn half_moved(&mut self, op: u16, value: u32, from: Place, before: Flags) {
        let from_memory = matches!(from, Place::M(..));
        match op >> 6 & 7 {
            2 | 3 if !from_memory => self.flags = before,
            2 | 3 => _ = self.logic(value, W),
            4 => {
                self.a[(op >> 9 & 7) as usize] = self.a[(op >> 9 & 7) as usize].wrapping_add(4);
                self.ird = op;
            }
            5 | 6 if !from_memory => (self.flags.v, self.flags.c) = (before.v, before.c),
            7 if op >> 9 & 7 == 1 && from_memory => _ = self.logic(value, W),
            _ => {}
        }
    }

    #[inline(always)]
    fn move_to(&mut self, bus: &mut impl Bus, op: u16, size: u32, from: Place, value: u32) -> Done {
        let (mode, x) = (op >> 6 & 7, (op >> 9 & 7) as usize);
        let step = if size == B && x == 7 { 2 } else { 1 << size };
        self.report = self.pc;
        match mode {
            0 => {
                self.set_d(x, value, size);
                self.next(bus)
            }
            2 if size != L || matches!(from, Place::M(..)) => {
                self.write(bus, self.a[x], value, size)?;
                self.next(bus)
            }
            2 | 3 => {
                let at = self.a[x];
                self.write_looking(bus, at, value, size)?;
                if mode == 3 {
                    self.a[x] = at.wrapping_add(step);
                }
                self.last(bus)
            }
            4 => {
                self.next(bus)?;
                let at = self.a[x].wrapping_sub(step);
                self.report = self.pc.wrapping_sub(2);
                self.a[x] = at;
                self.write_back(bus, at, value, size)
            }
            5 => {
                let at = self.a[x].wrapping_add(self.word(bus)? as i16 as u32);
                self.report = self.pc.wrapping_sub(2);
                if size == L && !matches!(from, Place::M(..)) {
                    self.write_looking(bus, at, value, size)?;
                    return self.last(bus);
                }
                self.write(bus, at, value, size)?;
                self.next(bus)
            }
            6 => {
                bus.idle(2);
                let at = self.indexed(bus, self.a[x])?;
                self.report = self.pc.wrapping_sub(2);
                if size == L && !matches!(from, Place::M(..)) {
                    self.write_looking(bus, at, value, size)?;
                    return self.last(bus);
                }
                self.write(bus, at, value, size)?;
                self.next(bus)
            }
            _ if x == 0 => {
                let at = self.word(bus)? as i16 as u32;
                self.report = self.pc.wrapping_sub(2);
                self.write(bus, at, value, size)?;
                self.next(bus)
            }
            _ => {
                let high = self.word(bus)? as u32;
                if let Place::M(..) = from {
                    // It writes before it fetches what is behind the address.
                    let at = high << 16 | self.irc as u32;
                    self.report = self.pc.wrapping_sub(2);
                    self.write(bus, at, value, size)?;
                    self.fetch(bus)?;
                } else {
                    let at = high << 16 | self.word(bus)? as u32;
                    self.report = self.pc.wrapping_sub(2);
                    self.write(bus, at, value, size)?;
                }
                self.next(bus)
            }
        }
    }

    #[inline(never)]
    fn line_0(&mut self, bus: &mut impl Bus, op: u16) -> Done {
        let (x, r, size) = ((op >> 9 & 7) as usize, op as usize & 7, op as u32 >> 6 & 3);
        if op & 0x138 == 0x108 {
            return self.move_p(bus, op);
        }
        if op & 0x100 != 0 || x == 4 {
            let fixed = op & 0x100 == 0;
            let modes = if size != 0 { DATA_CHANGE } else if fixed { DATA & 0x7FF } else { DATA };
            if !is_in(modes, op) {
                return self.refuse(bus, ILLEGAL);
            }
            let n = if fixed { self.word(bus)? as u32 } else { self.d[x] };
            if op & 0x38 == 0 {
                let n = n & 31;
                self.flags.z = self.d[r] >> n & 1 == 0;
                self.next(bus)?;
                let long = 2 * (n > 15) as u32;
                match size {
                    0 => bus.idle(2),
                    1 => {
                        self.d[r] ^= 1 << n;
                        bus.idle(2 + long);
                    }
                    2 => {
                        self.d[r] &= !(1 << n);
                        bus.idle(4 + long);
                    }
                    _ => {
                        self.d[r] |= 1 << n;
                        bus.idle(2 + long);
                    }
                }
                return Ok(());
            }
            let place = self.place(bus, op, B)?;
            let (value, bit) = (self.get(bus, place, B)?, 1 << (n & 7));
            self.flags.z = value & bit == 0;
            return match size {
                0 => {
                    self.next(bus)?;
                    bus.idle(if let Place::Value(_) = place { 2 } else { 0 });
                    Ok(())
                }
                1 => self.finish(bus, place, value ^ bit, B),
                2 => self.finish(bus, place, value & !bit, B),
                _ => self.finish(bus, place, value | bit, B),
            };
        }
        if op & 0x3F == 0x3C && matches!(x, 0 | 1 | 5) && size < 2 {
            if size == W && !self.supervisor {
                return self.refuse(bus, PRIVILEGE);
            }
            let (n, sr) = (self.word(bus)?, self.sr());
            bus.idle(8);
            let sr = match x {
                0 => sr | n,
                1 => sr & n,
                _ => sr ^ n,
            };
            if size == W { self.set_sr(sr) } else { self.set_ccr(sr) }
            return self.again(bus);
        }
        if x == 7 || size == 3 || !is_in(DATA_CHANGE, op) {
            return self.refuse(bus, ILLEGAL);
        }
        let b = self.value(bus, size)?;
        let place = self.place(bus, op, size)?;
        let a = self.get(bus, place, size)?;
        let in_register = size == L && matches!(place, Place::D(_));
        let value = match x {
            0 => self.logic(a | b, size),
            1 => self.logic(a & b, size),
            2 => self.sub(a, b, size),
            3 => self.add(a, b, size),
            5 => self.logic(a ^ b, size),
            _ => {
                self.compare(a, b, size);
                self.next(bus)?;
                bus.idle(if in_register { 2 } else { 0 });
                return Ok(());
            }
        };
        self.finish(bus, place, value, size)?;
        bus.idle(if in_register { 4 } else { 0 });
        Ok(())
    }

    /// The status may have changed the mode: fetches the word after the instruction once more.
    fn again(&mut self, bus: &mut impl Bus) -> Done {
        self.pc = self.pc.wrapping_sub(2);
        self.fetch(bus)?;
        self.next(bus)
    }

    fn move_p(&mut self, bus: &mut impl Bus, op: u16) -> Done {
        let (x, r) = ((op >> 9 & 7) as usize, op as usize & 7);
        let at = self.a[r].wrapping_add(self.word(bus)? as i16 as u32);
        let count = if op & 0x40 != 0 { 4 } else { 2 };
        if op & 0x80 != 0 {
            for i in 0..count {
                self.write(bus, at.wrapping_add(2 * i), self.d[x] >> (8 * (count - 1 - i)), B)?;
            }
        } else {
            let mut value = 0;
            for i in 0..count {
                if i + 1 == count {
                    self.look(bus);
                }
                value = value << 8 | self.read(bus, at.wrapping_add(2 * i), B, false)?;
            }
            self.set_d(x, value, if count == 4 { L } else { W });
            return self.last(bus);
        }
        self.next(bus)
    }

    #[inline(never)]
    fn line_4(&mut self, bus: &mut impl Bus, op: u16) -> Done {
        let (x, r, size) = ((op >> 9 & 7) as usize, op as usize & 7, op as u32 >> 6 & 3);
        match op & 0xFFF {
            _ if op & 0x1C0 == 0x1C0 => {
                if !is_in(CONTROL, op) {
                    return self.refuse(bus, ILLEGAL);
                }
                let at = self.address(bus, op, 2)?;
                self.a[x] = at;
                self.next(bus)
            }
            _ if op & 0x1C0 == 0x180 => {
                if !is_in(DATA, op) {
                    return self.refuse(bus, ILLEGAL);
                }
                let (most, value) = (self.operand(bus, op, W)? as i16, self.d[x] as i16);
                self.flags = Flags { x: self.flags.x, n: value < 0, z: value == 0, v: false, c: false };
                if value > most || value < 0 {
                    // It tries the upper end first.
                    let pc = self.pc.wrapping_sub(2);
                    return self.exception(bus, CHK, pc, if value < 0 && most.wrapping_sub(value) >= 0 { 10 } else { 8 });
                }
                bus.idle(6);
                self.next(bus)
            }
            0x0C0..=0x0FF => {
                if !is_in(DATA_CHANGE, op) {
                    return self.refuse(bus, ILLEGAL);
                }
                let place = self.place(bus, op, W)?;
                self.get(bus, place, W)?;
                let sr = self.sr() as u32;
                self.finish(bus, place, sr, W)?;
                bus.idle(if let Place::D(_) = place { 2 } else { 0 });
                Ok(())
            }
            0x4C0..=0x4FF | 0x6C0..=0x6FF => {
                if op & 0x200 != 0 && !self.supervisor {
                    return self.refuse(bus, PRIVILEGE);
                }
                if !is_in(DATA, op) {
                    return self.refuse(bus, ILLEGAL);
                }
                let value = self.operand(bus, op, W)? as u16;
                bus.idle(4);
                if op & 0x200 != 0 { self.set_sr(value) } else { self.set_ccr(value) }
                self.again(bus)
            }
            0x000..=0x0BF | 0x200..=0x2BF | 0x400..=0x4BF | 0x600..=0x6BF => {
                if !is_in(DATA_CHANGE, op) {
                    return self.refuse(bus, ILLEGAL);
                }
                let place = self.place(bus, op, size)?;
                let a = self.get(bus, place, size)?;
                let value = match x {
                    0 => self.sub_x(0, a, size),
                    1 => self.logic(0, size),
                    2 => self.sub(0, a, size),
                    _ => self.logic(!a, size),
                };
                self.finish(bus, place, value, size)?;
                bus.idle(if size == L && matches!(place, Place::D(_)) { 2 } else { 0 });
                Ok(())
            }
            0x800..=0x83F => {
                if !is_in(DATA_CHANGE, op) {
                    return self.refuse(bus, ILLEGAL);
                }
                let place = self.place(bus, op, B)?;
                let a = self.get(bus, place, B)?;
                let value = self.sub_decimal(0, a);
                self.finish(bus, place, value, B)?;
                bus.idle(if let Place::D(_) = place { 2 } else { 0 });
                Ok(())
            }
            0x840..=0x847 => {
                self.d[r] = self.logic(self.d[r].rotate_left(16), L);
                self.next(bus)
            }
            0x848..=0x87F => {
                if !is_in(CONTROL, op) {
                    return self.refuse(bus, ILLEGAL);
                }
                let indexed = matches!(op & 0x3F, 0x30..=0x37 | 0x3B);
                let at = self.address(bus, op, 0)?;
                if indexed {
                    self.look(bus);
                    bus.idle(2);
                }
                if matches!(op & 0x3F, 0x38 | 0x39) {
                    self.push(bus, at)?;
                    return self.next(bus);
                }
                if indexed {
                    self.last(bus)?;
                } else {
                    self.next(bus)?;
                }
                self.push(bus, at)
            }
            0x880..=0x887 => {
                let value = self.logic(self.d[r] as i8 as u32, W);
                self.set_d(r, value, W);
                self.next(bus)
            }
            0x8C0..=0x8C7 => {
                self.d[r] = self.logic(self.d[r] as i16 as u32, L);
                self.next(bus)
            }
            0x880..=0x8FF | 0xC80..=0xCFF => self.move_m(bus, op),
            0xAFC => self.refuse(bus, ILLEGAL),
            0xAC0..=0xAFF => {
                if !is_in(DATA_CHANGE, op) {
                    return self.refuse(bus, ILLEGAL);
                }
                let place = self.place(bus, op, B)?;
                let value = self.get(bus, place, B)?;
                self.logic(value, B);
                if let Place::M(at, _) = place {
                    // In one go, nobody else gets the bus.
                    bus.idle(2);
                    bus.write_locked(at & 0xFF_FFFE, (value | 0x80) as u8 as u16 * 0x101, if at & 1 == 0 { 0xFF00 } else { 0x00FF });
                    return self.next(bus);
                }
                self.finish(bus, place, value | 0x80, B)
            }
            0xA00..=0xABF => {
                if !is_in(DATA_CHANGE, op) {
                    return self.refuse(bus, ILLEGAL);
                }
                let value = self.operand(bus, op, size)?;
                self.logic(value, size);
                self.next(bus)
            }
            0xE40..=0xE4F => {
                // Behind the instruction.
                let pc = self.pc.wrapping_sub(2);
                self.exception(bus, 32 + (op as u32 & 15), pc, 4)
            }
            0xE50..=0xE57 => {
                let by = self.word(bus)? as i16 as u32;
                let at = self.a[7].wrapping_sub(4);
                // The stack pointer itself goes there as it was before.
                self.look(bus);
                self.push(bus, self.a[r])?;
                self.a[r] = at;
                self.a[7] = at.wrapping_add(by);
                self.last(bus)
            }
            0xE58..=0xE5F => {
                let at = self.a[r];
                self.report = self.pc;
                let high = self.read(bus, at, W, false)?;
                self.look(bus);
                self.a[7] = at.wrapping_add(4);
                self.a[r] = high << 16 | self.read(bus, at.wrapping_add(2), W, false)?;
                self.last(bus)
            }
            0xE60..=0xE77 if !(0xE71..=0xE71).contains(&(op & 0xFFF)) && !(0xE75..=0xE77).contains(&(op & 0xFFF)) => {
                if !self.supervisor {
                    return self.refuse(bus, PRIVILEGE);
                }
                match op & 0xFFF {
                    0xE60..=0xE67 => self.other_sp = self.a[r],
                    0xE68..=0xE6F => self.a[r] = self.other_sp,
                    0xE70 => {
                        bus.idle(128);
                        bus.reset();
                    }
                    0xE72 => {
                        // It fetches nothing: `pc` is that of the next instruction already.
                        self.set_sr(self.irc);
                        bus.idle(4);
                        self.stopped = true;
                        self.level = bus.level();
                        return Ok(());
                    }
                    0xE73 => {
                        let sr = self.read(bus, self.a[7], W, false)?;
                        let to = self.read(bus, self.a[7].wrapping_add(2), L, false)?;
                        self.a[7] = self.a[7].wrapping_add(6);
                        self.set_sr(sr as u16);
                        return self.go(bus, to);
                    }
                    _ => return self.refuse(bus, ILLEGAL),
                }
                self.next(bus)
            }
            0xE71 => self.next(bus),
            0xE75 => {
                let to = self.read(bus, self.a[7], L, false)?;
                self.a[7] = self.a[7].wrapping_add(4);
                self.go(bus, to)
            }
            0xE76 => {
                self.next(bus)?;
                if self.flags.v {
                    let pc = self.pc.wrapping_sub(4);
                    return self.exception(bus, TRAPV, pc, 0);
                }
                Ok(())
            }
            0xE77 => {
                let ccr = self.read(bus, self.a[7], W, false)?;
                let to = self.read(bus, self.a[7].wrapping_add(2), L, false)?;
                self.a[7] = self.a[7].wrapping_add(6);
                self.set_ccr(ccr as u16);
                self.go(bus, to)
            }
            0xE80..=0xEFF => {
                if !is_in(CONTROL, op) {
                    return self.refuse(bus, ILLEGAL);
                }
                // It doesn't fetch what is behind the instruction, except between the halves of a long address.
                let behind = self.pc.wrapping_sub(2);
                let (to, size) = match op & 0x3F {
                    0x10..=0x17 => (self.a[r], 0),
                    0x39 => {
                        let high = self.word(bus)? as u32;
                        (high << 16 | self.irc as u32, 4)
                    }
                    mode => {
                        let word = self.irc;
                        bus.idle(2);
                        let to = match mode {
                            0x28..=0x2F => self.a[r].wrapping_add(word as i16 as u32),
                            0x38 => word as i16 as u32,
                            0x3A => behind.wrapping_add(word as i16 as u32),
                            _ => {
                                bus.idle(4);
                                let i = (word >> 12 & 7) as usize;
                                let index = if word & 0x8000 != 0 { self.a[i] } else { self.d[i] };
                                let index = if word & 0x800 != 0 { index } else { index as i16 as u32 };
                                let base = if mode == 0x3B { behind } else { self.a[r] };
                                base.wrapping_add(index).wrapping_add(word as i8 as u32)
                            }
                        };
                        (to, 2)
                    }
                };
                if op & 0x40 == 0 && size > 0 {
                    self.report = behind.wrapping_add(size);
                }
                self.jump(bus, to)?;
                if op & 0x40 == 0 {
                    self.push(bus, behind.wrapping_add(size))?;
                }
                self.next(bus)
            }
            _ => self.refuse(bus, ILLEGAL),
        }
    }

    /// Only the address of an operand; `extra` clocks more with an index.
    fn address(&mut self, bus: &mut impl Bus, op: u16, extra: u32) -> Done<u32> {
        let at = match self.place(bus, op, W)? {
            Place::M(at, _) => at,
            _ => 0,
        };
        if matches!(op & 0x3F, 0x30..=0x37 | 0x3B) {
            bus.idle(extra);
        }
        Ok(at)
    }

    fn move_m(&mut self, bus: &mut impl Bus, op: u16) -> Done {
        let (r, mode, size) = (op as usize & 7, op >> 3 & 7, 1 + (op as u32 >> 6 & 1));
        let load = op & 0x400 != 0;
        if !is_in(if load { CONTROL | 8 } else { CONTROL_CHANGE | 16 }, op) {
            return self.refuse(bus, ILLEGAL);
        }
        let list = self.word(bus)?;
        self.report = self.pc;
        if mode == 4 {
            // Down, from A7 to D0. The register itself goes out as it was.
            let mut at = self.a[r];
            for i in (0..16).filter(|i| list >> i & 1 != 0) {
                let value = if i < 8 { self.a[7 - i] } else { self.d[15 - i] };
                at = at.wrapping_sub(1 << size);
                self.write_back(bus, at, value, size)?;
            }
            self.a[r] = at;
            return self.next(bus);
        }
        let (mut at, code) = match if mode == 3 { Place::M(self.a[r], false) } else { self.place(bus, op, size)? } {
            Place::M(at, code) => (at, code),
            _ => return Ok(()),
        };
        self.report = self.pc;
        for i in (0..16).filter(|i| list >> i & 1 != 0) {
            if load {
                let value = sign(self.read(bus, at, size, code)?, size);
                if i < 8 { self.d[i] = value } else { self.a[i - 8] = value }
            } else {
                let value = if i < 8 { self.d[i] } else { self.a[i - 8] };
                self.write(bus, at, value, size)?;
            }
            at = at.wrapping_add(1 << size);
        }
        if load {
            // One word more than it needs.
            self.read(bus, at, W, code)?;
        }
        if mode == 3 {
            self.a[r] = at;
        }
        self.next(bus)
    }

    #[inline(never)]
    fn multiply(&mut self, bus: &mut impl Bus, op: u16) -> Done {
        if !is_in(DATA, op) {
            return self.refuse(bus, ILLEGAL);
        }
        let x = (op >> 9 & 7) as usize;
        let b = self.operand(bus, op, W)?;
        self.next(bus)?;
        let (value, ones) = if op & 0x100 != 0 {
            ((self.d[x] as i16 as i32 * b as i16 as i32) as u32, ((b << 1) ^ b) as u16)
        } else {
            ((self.d[x] & 0xFFFF) * b, b as u16)
        };
        self.d[x] = self.logic(value, L);
        bus.idle(34 + 2 * ones.count_ones());
        Ok(())
    }

    #[inline(never)]
    fn divide(&mut self, bus: &mut impl Bus, op: u16) -> Done {
        if !is_in(DATA, op) {
            return self.refuse(bus, ILLEGAL);
        }
        let x = (op >> 9 & 7) as usize;
        let (b, a) = (self.operand(bus, op, W)?, self.d[x]);
        if b == 0 {
            self.flags = Flags { x: self.flags.x, ..Flags::default() };
            let pc = self.pc.wrapping_sub(2);
            return self.exception(bus, DIVIDED_BY_ZERO, pc, 8);
        }
        let signed = op & 0x100 != 0;
        bus.idle(if signed { signed_division(a as i32, b as i16) } else { division(a, b as u16) } - 4);
        let (quotient, rest, fits) = if signed {
            let (a, b) = (a as i32, b as i16 as i32);
            let quotient = a.wrapping_div(b);
            (quotient as u32, a.wrapping_rem(b) as u32, a != i32::MIN && quotient as i16 as i32 == quotient)
        } else {
            (a / b, a % b, a / b < 0x1_0000)
        };
        if fits {
            self.logic(quotient, W);
            self.d[x] = quotient & 0xFFFF | rest << 16;
        } else {
            self.flags = Flags { x: self.flags.x, n: true, z: false, v: true, c: false };
        }
        self.next(bus)
    }

    #[inline(never)]
    fn shift(&mut self, bus: &mut impl Bus, op: u16) -> Done {
        let (x, r, size) = ((op >> 9 & 7) as usize, op as usize & 7, op as u32 >> 6 & 3);
        let left = op & 0x100 != 0;
        if size == 3 {
            if x > 3 || !is_in(MEMORY_CHANGE, op) {
                return self.refuse(bus, ILLEGAL);
            }
            let place = self.place(bus, op, W)?;
            let value = self.get(bus, place, W)?;
            let value = self.shifted(value, 1, W, x as u16, left);
            return self.finish(bus, place, value, W);
        }
        let n = if op & 0x20 != 0 { self.d[x] & 63 } else if x == 0 { 8 } else { x as u32 };
        let value = self.shifted(self.d[r] & mask(size), n, size, op >> 3 & 3, left);
        self.set_d(r, value, size);
        self.next(bus)?;
        bus.idle(2 * n + if size == L { 4 } else { 2 });
        Ok(())
    }

    /// `kind`: 0 with the sign, 1 without, 2 around with X, 3 around.
    fn shifted(&mut self, value: u32, n: u32, size: u32, kind: u16, left: bool) -> u32 {
        let (bits, wide) = (8 << size, value as u64);
        let (mut v, mut x) = (false, self.flags.x);
        let (out, c) = match kind {
            _ if n == 0 => (value, kind == 2 && x),
            0 | 1 if left => {
                let out = if n < 64 { wide << n } else { 0 };
                if kind == 0 {
                    // Whether the sign ever changed on the way.
                    let gone = if n >= bits { mask(size) } else { mask(size) & !(mask(size) >> (n + 1).min(31) >> (n + 1 > 31) as u32) };
                    v = if n >= bits { value != 0 } else { value & gone != 0 && value & gone != gone };
                }
                x = n <= bits && out >> bits & 1 != 0;
                (out as u32, x)
            }
            0 => {
                let signed = sign(value, size) as i32 as i64;
                x = signed >> (n - 1) & 1 != 0;
                ((signed >> n) as u32, x)
            }
            1 => {
                x = wide >> (n - 1) & 1 != 0;
                ((wide >> n) as u32, x)
            }
            2 => {
                // X is one bit more.
                let (around, all) = (bits + 1, wide | (x as u64) << bits);
                let n = n % around;
                let by = if left { n } else { around - n } % around;
                let out = (all << by | all >> (around - by)) & ((1 << around) - 1);
                x = out >> bits & 1 != 0;
                (out as u32, x)
            }
            _ => {
                let by = if left { n % bits } else { (bits - n % bits) % bits };
                let out = (wide << by | wide >> (bits - by)) as u32 & mask(size);
                (out, if left { out & 1 != 0 } else { out & top(size) != 0 })
            }
        };
        let out = out & mask(size);
        self.flags = Flags { x, n: out & top(size) != 0, z: out == 0, v, c };
        out
    }
}

/// Clocks of DIVU with the last fetch.
fn division(mut a: u32, b: u16) -> u32 {
    let b = (b as u32) << 16;
    if a >= b {
        return 10;
    }
    let mut clocks = 76;
    for _ in 0..15 {
        let out = a & 0x8000_0000 != 0;
        a <<= 1;
        if out {
            a = a.wrapping_sub(b);
        } else {
            clocks += 4;
            if a >= b {
                a -= b;
                clocks -= 2;
            }
        }
    }
    clocks
}

/// Clocks of DIVS with the last fetch.
fn signed_division(a: i32, b: i16) -> u32 {
    let clocks = 12 + 2 * (a < 0) as u32;
    let (above, below) = (a.unsigned_abs(), b.unsigned_abs() as u32);
    if above >> 16 >= below {
        return clocks + 4;
    }
    let zeros = ((above / below) as u16 >> 1).count_zeros() - 1;
    let signs = if b >= 0 { if a >= 0 { 108 } else { 112 } } else { 110 };
    clocks + signs + 2 * zeros
}

kept!(Bad { at write code });
kept!(Cpu { d a other_sp pc ird irc flags trace supervisor mask level level_before stopped halted bad report });
