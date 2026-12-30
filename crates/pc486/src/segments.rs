//! Segments and their descriptors, and all ways to another code segment: far jumps, calls and returns, gates, interrupts.

use crate::flags::{self, AC, IF, IOPL, NT, RF, TF, VM};
use crate::memory::USER;
use crate::tasks::Why;
use crate::{Bus, Cpu, Done};

pub const ES: usize = 0;
pub const CS: usize = 1;
pub const SS: usize = 2;
pub const DS: usize = 3;
pub const FS: usize = 4;
pub const GS: usize = 5;

const PRESENT: u16 = 0x80;
/// Not one of the system's own.
const NORMAL: u16 = 0x10;
const CODE: u16 = 8;
/// Of code: runs with the privilege of who calls. Of data: goes downwards.
const CONFORMING: u16 = 4;
const DOWN: u16 = 4;
/// Of code: may be read. Of data: may be written.
const OPEN: u16 = 2;
const ACCESSED: u16 = 1;
const BIG: u16 = 0x4000;

/// A segment register with what the processor remembers of its descriptor. With 32 bytes each is found quicker than with 20.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(align(32))]
pub struct Segment {
    pub selector: u16,
    /// Access byte, and the descriptor's size bits above it.
    pub(crate) access: u16,
    pub base: u32,
    /// The last offset there is; of one that goes downwards the last one there isn't.
    pub limit: u32,
    /// Below this 4 bytes may be read, written without a further look. 0: always look.
    pub readable: u32,
    pub writable: u32,
}

impl Segment {
    /// As real mode has them.
    pub fn real(selector: u16) -> Self {
        Self { selector, access: 0x93, base: (selector as u32) << 4, limit: 0xFFFF, ..Self::default() }.settled()
    }

    /// In virtual 8086 mode everything is a program's own.
    fn virtual_8086(selector: u16) -> Self {
        Self { access: 0xF3, ..Self::real(selector) }.settled()
    }

    pub(crate) fn new(selector: u16, d: Descriptor) -> Self {
        Self { selector, access: (d.high >> 8) as u16 & 0xF0FF, base: d.base(), limit: d.limit(), ..Self::default() }.settled()
    }

    fn settled(mut self) -> Self {
        let up = self.is_code() || self.access & DOWN == 0;
        let free = if up { self.limit.saturating_sub(2) } else { 0 };
        self.readable = if self.may_read() { free } else { 0 };
        self.writable = if self.may_write() { free } else { 0 };
        self
    }

    pub(crate) fn big(&self) -> bool {
        self.access & BIG != 0
    }

    pub(crate) fn is_code(&self) -> bool {
        self.access & (NORMAL | CODE) == NORMAL | CODE
    }

    fn is_usable(&self) -> bool {
        self.access & (PRESENT | NORMAL) == PRESENT | NORMAL
    }

    pub(crate) fn may_read(&self) -> bool {
        self.is_usable() && (self.access & CODE == 0 || self.access & OPEN != 0)
    }

    pub(crate) fn may_write(&self) -> bool {
        self.is_usable() && self.access & (CODE | OPEN) == OPEN
    }

    fn privilege(&self) -> u8 {
        (self.access >> 5 & 3) as u8
    }

    pub(crate) fn is_null(&self) -> bool {
        self.access & PRESENT == 0
    }

    /// Whether these bytes are within its bounds.
    pub(crate) fn holds(&self, offset: u32, bytes: u32) -> bool {
        let last = offset as u64 + bytes as u64 - 1;
        if self.is_code() || self.access & DOWN == 0 || self.access & NORMAL == 0 {
            last <= self.limit as u64
        } else {
            offset > self.limit && last <= if self.big() { 0xFFFF_FFFF } else { 0xFFFF }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Descriptor {
    pub low: u32,
    pub high: u32,
    /// Its linear address.
    pub at: u32,
}

/// What came of a descriptor that was all right: programs load the same few again and again. True for as long as the same is in the table and
/// all that was asked is the same, so nobody has to throw it away.
#[derive(Clone, Copy, Default)]
pub(crate) struct Loaded {
    descriptor: (u32, u32),
    /// Privilege, whether it was for the stack, and that there is anything at all.
    how: u8,
    segment: Segment,
}

/// A power of 2.
pub(crate) const LOADED: usize = 32;

impl Descriptor {
    pub fn base(&self) -> u32 {
        self.low >> 16 | (self.high & 0xFF) << 16 | self.high & 0xFF00_0000
    }

    pub fn limit(&self) -> u32 {
        let limit = self.low & 0xFFFF | self.high & 0xF_0000;
        if self.high & 1 << 23 != 0 { limit << 12 | 0xFFF } else { limit }
    }

    fn access(&self) -> u16 {
        (self.high >> 8) as u16 & 0xFF
    }

    pub fn present(&self) -> bool {
        self.access() & PRESENT != 0
    }

    pub fn privilege(&self) -> u8 {
        (self.access() >> 5 & 3) as u8
    }

    pub fn is_normal(&self) -> bool {
        self.access() & NORMAL != 0
    }

    pub fn is_code(&self) -> bool {
        self.access() & (NORMAL | CODE) == NORMAL | CODE
    }

    pub fn is_data(&self) -> bool {
        self.access() & (NORMAL | CODE) == NORMAL
    }

    /// Reading for code, writing for data.
    pub fn is_open(&self) -> bool {
        self.access() & OPEN != 0
    }

    pub fn conforms(&self) -> bool {
        self.is_code() && self.access() & CONFORMING != 0
    }

    /// Of the system's own.
    pub fn kind(&self) -> u16 {
        self.access() & 15
    }

    /// Of a gate: where it leads.
    fn target(&self) -> (u16, u32) {
        ((self.low >> 16) as u16, self.low & 0xFFFF | if self.kind() & 8 != 0 { self.high & 0xFFFF_0000 } else { 0 })
    }
}

/// A stack that isn't the current one yet.
struct Stack {
    segment: Segment,
    sp: u32,
    user: usize,
}

/// Every instruction counts as one, which is about two clocks of a 486. These take so many more there, and programs that go in and out of
/// protected mode while they wait would do nothing else. What is counted twice (an interrupt also enters code) is a part of it each time.
pub(crate) mod cost {
    pub const SEGMENT: u64 = 4;
    pub const CODE: u64 = 9;
    pub const INTERRUPT: u64 = 12;
    pub const RETURN: u64 = 7;
    pub const CONTROL: u64 = 8;
    pub const TABLE: u64 = 5;
}

impl<B: Bus> Cpu<B> {
    fn table(&self, selector: u16) -> (u32, u32) {
        match selector & 4 {
            0 => self.gdt,
            _ if self.ldt.is_null() => (0, 0),
            _ => (self.ldt.base, self.ldt.limit),
        }
    }

    /// `None` inside: there is none by this number.
    pub(crate) fn look_up(&mut self, selector: u16) -> Option<Option<Descriptor>> {
        let (base, limit) = self.table(selector);
        if (selector | 7) as u32 > limit {
            return Some(None);
        }
        let at = base.wrapping_add((selector & !7) as u32);
        Some(Some(Descriptor { low: self.system_load::<2>(at)?, high: self.system_load::<2>(at.wrapping_add(4))?, at }))
    }

    pub(crate) fn descriptor(&mut self, selector: u16, vector: u8) -> Option<Descriptor> {
        match self.look_up(selector)? {
            Some(d) => Some(d),
            None => self.fail(vector, Some(selector & !3)),
        }
    }

    fn mark_used(&mut self, d: Descriptor) -> Done {
        if d.access() & ACCESSED == 0 {
            self.system_store::<0>(d.at.wrapping_add(5), (d.access() | ACCESSED) as u32)?;
        }
        Some(())
    }

    /// MOV, POP, LDS ... to any but CS.
    pub(crate) fn load_segment(&mut self, i: usize, selector: u16) -> Done {
        if !self.descriptors() {
            let s = if self.virtual_8086() {
                Segment::virtual_8086(selector)
            } else {
                // The bounds stay: that is how programs of real mode reach all memory.
                Segment { selector, base: (selector as u32) << 4, access: self.seg[i].access & BIG | 0x93, ..self.seg[i] }.settled()
            };
            self.set_segment(i, s);
            return Some(());
        }
        let code = selector & !3;
        let how = 0x80 | self.cpl << 1 | (i == SS) as u8;
        let place = (selector >> 3) as usize & (LOADED - 1);
        let (base, limit) = self.table(selector);
        // Zero is no number of a descriptor, and nothing is remembered of it.
        if (selector | 7) as u32 <= limit
            && let Some(descriptor) = self.quick_pair(base.wrapping_add((selector & !7) as u32))
        {
            let known = &self.loaded[place];
            if (known.descriptor, known.how, known.segment.selector) == (descriptor, how, selector) {
                self.count += cost::SEGMENT;
                self.set_segment(i, known.segment);
                return Some(());
            }
        }
        self.load_descriptor(i, selector)?;
        if code != 0
            && let Some(descriptor) = self.quick_pair(base.wrapping_add((selector & !7) as u32))
        {
            self.loaded[place] = Loaded { descriptor, how, segment: self.seg[i] };
        }
        Some(())
    }

    fn load_descriptor(&mut self, i: usize, selector: u16) -> Done {
        let code = selector & !3;
        if i == SS {
            self.count += cost::SEGMENT;
            let s = self.stack_segment(selector, self.cpl, 13)?;
            self.set_segment(i, s);
            return Some(());
        }
        if code == 0 {
            self.set_segment(i, Segment { selector, ..Segment::default() });
            return Some(());
        }
        self.count += cost::SEGMENT;
        let d = self.descriptor(selector, 13)?;
        let least = self.cpl.max((selector & 3) as u8);
        if !d.is_normal() || d.is_code() && !d.is_open() || !d.conforms() && d.privilege() < least {
            return self.gp(code);
        }
        if !d.present() {
            return self.fail(11, Some(code));
        }
        self.mark_used(d)?;
        self.set_segment(i, Segment::new(selector, d));
        Some(())
    }

    /// Checks one for the stack of this privilege. What is wrong with it is an exception 13, or 10 if it came out of a task.
    pub(crate) fn stack_segment(&mut self, selector: u16, privilege: u8, vector: u8) -> Option<Segment> {
        let code = selector & !3;
        if code == 0 {
            return self.fail(vector, Some(0));
        }
        let d = self.descriptor(selector, vector)?;
        if (selector & 3) as u8 != privilege || d.privilege() != privilege || !d.is_data() || !d.is_open() {
            return self.fail(vector, Some(code));
        }
        if !d.present() {
            return self.fail(12, Some(code));
        }
        self.mark_used(d)?;
        Some(Segment::new(selector, d))
    }

    pub(crate) fn set_privilege(&mut self, privilege: u8) {
        self.cpl = privilege;
        self.user = if privilege == 3 { USER } else { 0 };
    }

    fn enter_code(&mut self, selector: u16, d: Descriptor, eip: u32, privilege: u8) {
        self.count += cost::CODE;
        self.set_segment(CS, Segment::new(selector & !3 | privilege as u16, d));
        self.set_privilege(privilege);
        self.eip = eip;
    }

    /// CS without descriptors.
    fn enter_real(&mut self, selector: u16, eip: u32) {
        let s = if self.virtual_8086() { Segment::virtual_8086(selector) } else { Segment { selector, base: (selector as u32) << 4, access: self.seg[CS].access & BIG | 0x93, ..self.seg[CS] }.settled() };
        self.set_segment(CS, s);
        self.eip = eip;
    }

    pub(crate) fn set_virtual_cs(&mut self, selector: u16) {
        self.set_segment(CS, Segment::virtual_8086(selector));
    }

    fn push_to<const S: u8>(&mut self, stack: &mut Stack, value: u32) -> Done {
        let mask = if stack.segment.big() { !0 } else { 0xFFFF };
        let sp = stack.sp.wrapping_sub(1 << S) & mask;
        if !stack.segment.holds(sp, 1 << S) || !stack.segment.may_write() {
            return self.fail(12, Some(stack.segment.selector & !3));
        }
        self.slow_store(stack.segment.base.wrapping_add(sp), S, value, stack.user)?;
        stack.sp = stack.sp & !mask | sp;
        Some(())
    }

    fn push_sized(&mut self, stack: &mut Stack, wide: bool, value: u32) -> Done {
        if wide { self.push_to::<2>(stack, value) } else { self.push_to::<1>(stack, value) }
    }

    fn own_stack(&self) -> Stack {
        Stack { segment: self.seg[SS], sp: self.r[4], user: self.user }
    }

    /// The task knows a stack for each privilege.
    fn inner_stack(&mut self, privilege: u8) -> Option<Stack> {
        let (selector, sp) = self.task_stack(privilege)?;
        Some(Stack { segment: self.stack_segment(selector, privilege, 10)?, sp, user: 0 })
    }

    fn take_stack(&mut self, stack: Stack) {
        self.set_segment(SS, stack.segment);
        self.set_sp(stack.sp);
    }

    /// JMP and CALL (`back`: where to come back to) to another segment. S: size of what is pushed.
    pub(crate) fn far<const S: u8>(&mut self, selector: u16, offset: u32, back: Option<u32>) -> Done {
        if !self.descriptors() {
            if offset > self.seg[CS].limit {
                return self.gp(0);
            }
            if let Some(back) = back {
                let mut stack = self.own_stack();
                self.push_to::<S>(&mut stack, self.seg[CS].selector as u32)?;
                self.push_to::<S>(&mut stack, back)?;
                self.set_sp(stack.sp);
            }
            self.enter_real(selector, offset);
            return Some(());
        }
        let code = selector & !3;
        if code == 0 {
            return self.gp(0);
        }
        let d = self.descriptor(selector, 13)?;
        let asked = (selector & 3) as u8;
        if d.is_code() {
            if if d.conforms() { d.privilege() > self.cpl } else { asked > self.cpl || d.privilege() != self.cpl } {
                return self.gp(code);
            }
            if !d.present() {
                return self.fail(11, Some(code));
            }
            if offset > d.limit() {
                return self.gp(0);
            }
            if let Some(back) = back {
                let mut stack = self.own_stack();
                self.push_to::<S>(&mut stack, self.seg[CS].selector as u32)?;
                self.push_to::<S>(&mut stack, back)?;
                self.set_sp(stack.sp);
            }
            self.mark_used(d)?;
            self.enter_code(selector, d, offset, self.cpl);
            return Some(());
        }
        if d.is_normal() || d.privilege() < self.cpl.max(asked) {
            return self.gp(code);
        }
        let why = if back.is_some() { Why::Call } else { Why::Jump };
        // The task goes on behind this instruction one day.
        match d.kind() {
            1 | 9 => {
                if !d.present() {
                    return self.fail(11, Some(code));
                }
                self.switch_task(selector, d, why, None)
            }
            5 => {
                if !d.present() {
                    return self.fail(11, Some(code));
                }
                let (selector, _) = d.target();
                let d = self.task_of_gate(selector)?;
                self.switch_task(selector, d, why, None)
            }
            4 | 12 => {
                if !d.present() {
                    return self.fail(11, Some(code));
                }
                self.through_gate(d, back)
            }
            _ => self.gp(code),
        }
    }

    fn through_gate(&mut self, gate: Descriptor, back: Option<u32>) -> Done {
        let (selector, offset) = gate.target();
        let (code, wide) = (selector & !3, gate.kind() & 8 != 0);
        if code == 0 {
            return self.gp(0);
        }
        let d = self.descriptor(selector, 13)?;
        if !d.is_code() || d.privilege() > self.cpl {
            return self.gp(code);
        }
        let inner = !d.conforms() && d.privilege() < self.cpl;
        if back.is_none() && inner {
            return self.gp(code);
        }
        if !d.present() {
            return self.fail(11, Some(code));
        }
        if offset > d.limit() {
            return self.gp(0);
        }
        let Some(back) = back else {
            self.mark_used(d)?;
            self.enter_code(selector, d, offset, self.cpl);
            return Some(());
        };
        let mut stack = if inner { self.inner_stack(d.privilege())? } else { self.own_stack() };
        if inner {
            self.push_sized(&mut stack, wide, self.seg[SS].selector as u32)?;
            self.push_sized(&mut stack, wide, self.r[4])?;
            for i in (0..gate.high & 31).rev() {
                let v = if wide { self.peek::<2>(i)? } else { self.peek::<1>(i)? };
                self.push_sized(&mut stack, wide, v)?;
            }
        }
        self.push_sized(&mut stack, wide, self.seg[CS].selector as u32)?;
        self.push_sized(&mut stack, wide, back)?;
        self.mark_used(d)?;
        let privilege = if inner { d.privilege() } else { self.cpl };
        self.take_stack(stack);
        self.enter_code(selector, d, offset, privilege);
        Some(())
    }

    /// An interrupt or exception, `soft`: by an instruction. EIP is where to come back to.
    pub(crate) fn deliver(&mut self, vector: u8, code: Option<u16>, soft: bool) -> Done {
        self.count += cost::INTERRUPT;
        let old = self.flags.get();
        if !self.protected() {
            let at = vector as u32 * 4;
            if at + 3 > self.idt.1 {
                return self.gp(0);
            }
            let to = self.system_load::<2>(self.idt.0.wrapping_add(at))?;
            let mut stack = self.own_stack();
            for v in [old, self.seg[CS].selector as u32, self.eip] {
                self.push_to::<1>(&mut stack, v)?;
            }
            self.set_sp(stack.sp);
            self.flags.put(IF | TF | AC, false);
            self.enter_real((to >> 16) as u16, to & 0xFFFF);
            return Some(());
        }
        // Not by an instruction: the lowest bit of error codes says so.
        let extern_ = !soft as u16;
        let entry = (vector as u16) << 3 | 2;
        if (vector as u32) << 3 | 7 > self.idt.1 {
            return self.gp(entry | extern_);
        }
        let at = self.idt.0.wrapping_add((vector as u32) << 3);
        let gate = Descriptor { low: self.system_load::<2>(at)?, high: self.system_load::<2>(at.wrapping_add(4))?, at };
        if gate.is_normal() || !matches!(gate.kind(), 5 | 6 | 7 | 14 | 15) || soft && gate.privilege() < self.cpl {
            return self.gp(entry | extern_);
        }
        if !gate.present() {
            return self.fail(11, Some(entry | extern_));
        }
        let (selector, offset) = gate.target();
        if gate.kind() == 5 {
            let d = self.task_of_gate(selector)?;
            return self.switch_task(selector, d, Why::Interrupt, code);
        }
        let wide = gate.kind() & 8 != 0;
        let target = selector & !3;
        if target == 0 {
            return self.gp(extern_);
        }
        let d = match self.look_up(selector)? {
            Some(d) if d.is_code() && d.privilege() <= self.cpl => d,
            _ => return self.gp(target | extern_),
        };
        if !d.present() {
            return self.fail(11, Some(target | extern_));
        }
        let inner = !d.conforms() && d.privilege() < self.cpl;
        let from_virtual = self.virtual_8086();
        if from_virtual && (!inner || d.privilege() != 0) {
            return self.gp(target | extern_);
        }
        if offset > d.limit() {
            return self.gp(extern_);
        }
        let mut stack = if inner { self.inner_stack(d.privilege())? } else { self.own_stack() };
        if from_virtual {
            for i in [GS, FS, DS, ES] {
                self.push_sized(&mut stack, wide, self.seg[i].selector as u32)?;
            }
        }
        if inner {
            self.push_sized(&mut stack, wide, self.seg[SS].selector as u32)?;
            self.push_sized(&mut stack, wide, self.r[4])?;
        }
        for v in [old, self.seg[CS].selector as u32, self.eip].into_iter().chain(code.map(u32::from)) {
            self.push_sized(&mut stack, wide, v)?;
        }
        self.mark_used(d)?;
        let privilege = if inner { d.privilege() } else { self.cpl };
        self.flags.put(TF | NT | RF | VM, false);
        if gate.kind() & 1 == 0 {
            self.flags.put(IF, false);
        }
        if from_virtual {
            for i in [GS, FS, DS, ES] {
                self.set_segment(i, Segment::default());
            }
        }
        self.take_stack(stack);
        self.enter_code(selector, d, offset, privilege);
        Some(())
    }

    /// RET to another segment, `more`: bytes to leave out above.
    pub(crate) fn far_return<const S: u8>(&mut self, more: u32) -> Done {
        let (eip, selector) = (self.peek::<S>(0)?, self.peek::<S>(1)? as u16);
        if !self.descriptors() {
            if eip > self.seg[CS].limit {
                return self.gp(0);
            }
            self.set_sp(self.r[4].wrapping_add((2 << S) + more));
            self.enter_real(selector, eip);
            return Some(());
        }
        self.return_to::<S>(eip, selector, 2, more)
    }

    /// To the same or a lower privilege. `values` were on the stack, then the lower one's stack.
    fn return_to<const S: u8>(&mut self, eip: u32, selector: u16, values: u32, more: u32) -> Done {
        let code = selector & !3;
        if code == 0 {
            return self.gp(0);
        }
        let d = self.descriptor(selector, 13)?;
        let to = (selector & 3) as u8;
        if !d.is_code() || to < self.cpl || if d.conforms() { d.privilege() > to } else { d.privilege() != to } {
            return self.gp(code);
        }
        if !d.present() {
            return self.fail(11, Some(code));
        }
        if eip > d.limit() {
            return self.gp(0);
        }
        if to == self.cpl {
            self.mark_used(d)?;
            self.set_sp(self.r[4].wrapping_add((values << S) + more));
            self.enter_code(selector, d, eip, to);
            return Some(());
        }
        let at = |c: &Self, n: u32| c.r[4].wrapping_add((n << S) + more) & c.stack;
        let (sp, ss) = (self.load::<S>(SS as u8, at(self, values))?, self.load::<S>(SS as u8, at(self, values + 1))? as u16);
        let segment = self.stack_segment(ss, to, 13)?;
        self.mark_used(d)?;
        self.set_segment(SS, segment);
        // Of ESP all is restored that was given.
        if S == 2 && segment.big() { self.r[4] = sp } else { self.r[4] = self.r[4] & 0xFFFF_0000 | sp & 0xFFFF }
        self.set_sp(self.r[4].wrapping_add(more));
        self.enter_code(selector, d, eip, to);
        self.drop_segments();
        Some(())
    }

    /// What a lower privilege mustn't use isn't left to it.
    fn drop_segments(&mut self) {
        for i in [ES, DS, FS, GS] {
            let s = self.seg[i];
            if s.access & PRESENT != 0 && s.privilege() < self.cpl && !(s.is_code() && s.access & CONFORMING != 0) {
                self.set_segment(i, Segment::default());
            }
        }
    }

    pub(crate) fn interrupt_return<const S: u8>(&mut self) -> Done {
        self.count += cost::RETURN;
        if self.protected() && self.flags.has(NT) && !self.virtual_8086() {
            return self.return_from_task();
        }
        if self.virtual_8086() && self.flags.iopl() != 3 {
            return self.gp(0);
        }
        let (eip, selector, new) = (self.peek::<S>(0)?, self.peek::<S>(1)? as u16, self.peek::<S>(2)?);
        if !self.descriptors() {
            if eip > self.seg[CS].limit {
                return self.gp(0);
            }
            self.set_sp(self.r[4].wrapping_add(3 << S));
            self.enter_real(selector, eip);
            self.set_program_flags::<S>(new, RF);
            return Some(());
        }
        if S == 2 && new & VM != 0 && self.cpl == 0 {
            let mut v = [0; 6];
            for (i, v) in v.iter_mut().enumerate() {
                *v = self.peek::<2>(3 + i as u32)?;
            }
            self.flags.set(new & flags::ALL);
            self.see_interrupts();
            for (i, selector) in [(SS, v[1]), (ES, v[2]), (DS, v[3]), (FS, v[4]), (GS, v[5]), (CS, selector as u32)] {
                self.set_segment(i, Segment::virtual_8086(selector as u16));
            }
            self.r[4] = v[0];
            self.set_privilege(3);
            self.eip = eip & 0xFFFF;
            return Some(());
        }
        let (privilege, iopl) = (self.cpl, self.flags.iopl());
        self.return_to::<S>(eip, selector, 3, 0)?;
        self.put_flags::<S>(new, RF, privilege, iopl);
        Some(())
    }

    /// Flags as POPF and IRET may change them. `also`: RF, or none.
    pub(crate) fn set_program_flags<const S: u8>(&mut self, new: u32, also: u32) {
        let privilege = if self.descriptors() { self.cpl } else if self.virtual_8086() { 3 } else { 0 };
        self.put_flags::<S>(new, also, privilege, self.flags.iopl());
    }

    fn put_flags<const S: u8>(&mut self, new: u32, also: u32, privilege: u8, iopl: u8) {
        let mut may = flags::ALL & !(VM | RF) | also;
        if S == 1 {
            may &= 0xFFFF;
        }
        if privilege > 0 {
            may &= !IOPL;
        }
        if privilege > iopl {
            may &= !IF;
        }
        self.flags.set(self.flags.get() & !may | new & may);
        self.see_interrupts();
    }
}
