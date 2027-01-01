//! The console without its processor: the memory map with the different speeds, the clock, what happens at which place of a line, the registers of the processor's chip, and
//! moving memory without the processor.
//!
//! All times are clocks of 21.48 MHz (PAL: 21.28) since the console was switched on. Every cycle of the processor is one access: it moves the clock by 6, 8 or 12, and if
//! something was due meanwhile it happens before the next one.

use alloc::{boxed::Box, vec::Vec};

use crate::apu::Apu;
use crate::cart::{Cart, Kind, Page};
use crate::cpu::Bus;
use crate::pad::Ports;
use crate::ppu::Ppu;
use crate::state::kept;
use crate::{Region, chips::Chips};

pub const NEVER: u64 = u64::MAX;

/// Places in a line, in clocks.
const VBLANK: u64 = 2;
const HDMA_BEGIN: u64 = 24;
const REFRESH: u64 = 536;
const HDMA: u64 = 1112;
/// Reading the controllers by itself.
const JOYPADS: u64 = 130;
const JOYPADS_TAKE: u64 = 4224;

#[derive(Clone, Copy, Debug)]
struct Channel {
    how: u8,
    port: u8,
    from: u16,
    bank: u8,
    /// How many bytes, or where the values of a table are.
    count: u16,
    count_bank: u8,
    table: u16,
    lines: u8,
    unused: u8,
    /// The table is at its end; and whether this line has a value.
    over: bool,
    now: bool,
}
kept!(Channel { how port from bank count count_bank table lines unused over now });

impl Default for Channel {
    fn default() -> Self {
        Channel { how: 0xFF, port: 0xFF, from: 0xFFFF, bank: 0xFF, count: 0xFFFF, count_bank: 0xFF, table: 0xFFFF, lines: 0xFF, unused: 0xFF, over: false, now: false }
    }
}

/// For each kind of transfer the ports of its bytes.
const UNITS: [&[u8]; 8] = [&[0], &[0, 1], &[0, 0], &[0, 0, 1, 1], &[0, 1, 2, 3], &[0, 1, 0, 1], &[0, 0], &[0, 0, 1, 1]];

/// Clocks that something may be behind the processor in a state.
pub const LATE: u64 = 1 << 20;

type Work = [u8; 0x2_0000];

#[derive(Clone)]
pub struct Board {
    pub now: u64,
    /// When the last cycle began: only what the interrupt lines said until then counts at the end of an instruction.
    pub last: u64,
    /// Until then nothing happens but the processor's own accesses.
    event: u64,
    pages: Box<[Page; 2048]>,
    pub work: Box<Work>,
    /// What is still on the bus.
    open: u8,
    pub cart: Cart,
    pub chips: Chips,
    pub ppu: Ppu,
    pub apu: Apu,
    pub ports: Ports,
    region: Region,

    // Where the beam is.
    line: u16,
    line_start: u64,
    /// What comes next in this line, and when.
    stage: u8,
    stage_at: u64,
    second_field: bool,
    /// Pictures that are over and that nobody has asked for yet: for each how much sound there was at its end. Moving much memory at once takes longer than a picture.
    pub ends: Vec<u32>,

    // Interrupts: since when they are wanted.
    pub nmi_at: u64,
    pub irq_at: u64,
    irq_next: u64,
    in_vblank: bool,
    nmi_flag: bool,

    // Registers.
    enable: u8,
    out: u8,
    times: [u16; 2],
    fast: bool,
    work_at: u32,
    factor: u8,
    dividend: u16,
    /// Multiplying and dividing take a cycle for each bit.
    sum: u16,
    quotient: u16,
    shift: u32,
    steps: u8,
    divides: bool,
    since: u64,
    joypads: [u16; 4],
    joypads_until: u64,

    channels: [Channel; 8],
    dma: u8,
    /// Cycles until it begins, 0: it doesn't.
    dma_soon: u8,
    hdma: u8,
    in_dma: bool,
    /// A processor in the cartridge wants something.
    pub called: bool,
}
kept!(Board {
    now last event work open chips ppu apu ports line line_start stage stage_at second_field ends nmi_at irq_at irq_next in_vblank nmi_flag enable out times fast work_at
    factor dividend sum quotient shift steps divides since joypads joypads_until channels dma dma_soon hdma called; cart pages region in_dma
});

impl Board {
    pub fn new(cart: Cart, region: Region) -> Board {
        let chips = Chips::new(&cart, region.lines());
        let mut board = Board {
            now: 0,
            last: 0,
            event: 0,
            pages: Box::new([Page::default(); 2048]),
            // What memory has after switching on is chance: a few games want it not to be 0.
            work: alloc::vec![0x55; 0x2_0000].into_boxed_slice().try_into().unwrap_or_else(|_| Box::new([0x55; 0x2_0000])),
            open: 0,
            cart,
            chips,
            ppu: Ppu::new(region == Region::Pal),
            apu: Apu::new(region.sound_speed()),
            ports: Ports::default(),
            region,
            // Where pictures begin here, so that the first one is a whole one.
            line: 225,
            line_start: 0,
            stage: 0,
            stage_at: VBLANK,
            second_field: false,
            ends: Vec::new(),
            nmi_at: NEVER,
            irq_at: NEVER,
            irq_next: NEVER,
            in_vblank: true,
            nmi_flag: false,
            enable: 0,
            out: 0xFF,
            times: [0x1FF; 2],
            fast: false,
            work_at: 0,
            factor: 0xFF,
            dividend: 0xFFFF,
            sum: 0,
            quotient: 0,
            shift: 0,
            steps: 0,
            divides: false,
            since: 0,
            joypads: [0; 4],
            joypads_until: 0,
            channels: [Channel::default(); 8],
            dma: 0,
            dma_soon: 0,
            hdma: 0,
            in_dma: false,
            called: false,
        };
        board.map();
        board
    }

    /// The memory map, also after a state was loaded.
    pub fn map(&mut self) {
        if let Some(partner) = &mut self.chips.partner {
            partner.settle(&self.cart);
        }
        for number in 0..2048 {
            let mut page = match &self.chips.partner {
                Some(partner) => partner.page(&self.cart, number),
                None => self.cart.page(number),
            };
            // Only what is in the cartridge can be fast, and only in the upper half.
            let in_cart = number & 0x204 != 0;
            if self.fast && number >= 0x400 && in_cart {
                page.clocks = 6;
            }
            self.pages[number] = page;
        }
    }

    pub fn reset(&mut self) {
        self.ppu.reset();
        self.apu.run(self.now);
        self.apu.reset();
        (self.enable, self.out, self.fast, self.dma, self.dma_soon, self.hdma) = (0, 0xFF, false, 0, 0, 0);
        (self.nmi_at, self.irq_at, self.irq_next, self.nmi_flag) = (NEVER, NEVER, NEVER, false);
        self.event = self.now;
        self.chips.reset(&self.cart);
        self.called = false;
        self.map();
    }

    // The clock.

    fn in_line(&self) -> u32 {
        (self.now - self.line_start) as u32
    }

    /// Clocks of the current line: one is shorter without interlace, one longer with it, so that the colours stay right.
    fn line_clocks(&self) -> u64 {
        let interlaced = self.ppu.regs.interlaced();
        match self.region {
            Region::Ntsc if self.line == 240 && !interlaced && self.second_field => 1360,
            Region::Pal if self.line == 311 && interlaced && self.second_field => 1368,
            _ => 1364,
        }
    }

    fn lines(&self) -> u16 {
        self.region.lines() + (self.ppu.regs.interlaced() && !self.second_field) as u16
    }

    /// The counter across. Two of its dots are longer.
    fn dot(&self) -> u16 {
        (match self.in_line() {
            c @ 0..1292 => c / 4,
            1292..1298 => 323,
            c @ 1298..1310 => 324 + (c - 1298) / 4,
            1310..1316 => 327,
            c => (328 + (c - 1316) / 4).min(340),
        }) as u16
    }

    #[inline(always)]
    fn tick(&mut self, clocks: u8) {
        self.last = self.now;
        self.now += clocks as u64;
        if self.now >= self.event {
            self.happen();
        }
    }

    /// The processor waits: straight to what happens next.
    pub fn wait(&mut self) {
        self.last = self.now;
        self.now = self.now.max(self.event) + 6;
        self.happen();
    }

    #[cold]
    #[inline(never)]
    fn happen(&mut self) {
        self.meanwhile();
        self.chip_up();
        if self.dma_soon > 0 {
            self.dma_soon -= 1;
            if self.dma_soon == 0 {
                self.move_memory();
            }
        }
        self.plan();
    }

    /// The processor in the cartridge, up to now.
    fn chip_up(&mut self) {
        if let Some(partner) = &mut self.chips.partner {
            partner.run(self.now, &mut self.cart);
            self.follow_chip();
        }
    }

    /// What it did may change what the console sees.
    #[inline(always)]
    fn follow_chip(&mut self) {
        let Some(partner) = &mut self.chips.partner else { return };
        self.called = partner.calls();
        if partner.wants_map() {
            return self.map();
        }
        if let Some(takes) = partner.takes_rom() {
            let (from, to) = if takes { (Kind::Rom, Kind::Vectors) } else { (Kind::Vectors, Kind::Rom) };
            for page in self.pages.iter_mut() {
                page.kind = if page.kind == from { to } else { page.kind };
            }
        }
    }

    /// Its registers and its memory.
    fn read_chip(&mut self, at: u16) -> u8 {
        self.chip_up();
        let Some(partner) = &mut self.chips.partner else { return self.open };
        let value = partner.read(at, &self.cart);
        self.called = partner.calls();
        value.unwrap_or(self.open)
    }

    fn write_chip(&mut self, at: u16, value: u8) {
        self.chip_up();
        if let Some(partner) = &mut self.chips.partner {
            partner.write(at, value, &mut self.cart);
            self.follow_chip();
        }
    }

    fn plan(&mut self) {
        self.event = if self.dma_soon > 0 { 0 } else { self.stage_at.min(self.irq_next) };
    }

    /// Everything that was due up to now, in order.
    fn meanwhile(&mut self) {
        loop {
            if self.irq_next <= self.stage_at && self.irq_next <= self.now {
                if self.irq_at == NEVER {
                    self.irq_at = self.irq_next;
                }
                let after = self.irq_next;
                self.plan_irq(after);
            } else if self.stage_at <= self.now {
                self.next_stage();
            } else {
                return;
            }
        }
    }

    fn next_stage(&mut self) {
        let vblank = self.ppu.regs.height() + 1;
        self.stage += 1;
        let next = match self.stage {
            1 => {
                if self.line == vblank {
                    (self.in_vblank, self.nmi_flag) = (true, true);
                    if self.enable & 0x80 != 0 {
                        self.nmi_at = self.stage_at;
                    }
                    if self.enable & 1 != 0 {
                        self.joypads_until = self.line_start + JOYPADS + JOYPADS_TAKE;
                        self.joypads = [self.ports.0[0].sixteen(), self.ports.0[1].sixteen(), 0, 0];
                    }
                }
                HDMA_BEGIN
            }
            2 => {
                if self.line == 0 {
                    self.begin_hdma();
                } else if self.line == vblank {
                    self.ppu.oam_reset();
                }
                REFRESH
            }
            3 => {
                // The memory is refreshed.
                self.now += 40;
                HDMA
            }
            4 => {
                if !self.in_vblank {
                    self.run_hdma();
                }
                self.line_clocks()
            }
            _ => {
                self.next_line(vblank);
                VBLANK
            }
        };
        self.stage_at = self.line_start + next;
    }

    fn next_line(&mut self, vblank: u16) {
        self.line_start += self.line_clocks();
        self.line += 1;
        if self.line >= self.lines() {
            self.line = 0;
            self.second_field = !self.second_field;
            (self.in_vblank, self.nmi_flag) = (false, false);
            self.ppu.second_field = self.second_field;
        }
        self.ppu.begin_line(self.line);
        if self.line == vblank {
            self.ppu.end_picture();
            self.apu.run(self.now);
            self.ends.push(self.apu.sound().len() as u32);
        }
        self.stage = 0;
        if self.irq_next == NEVER {
            self.plan_irq(self.line_start);
        }
    }

    /// The next time in this line, after `after`, at which the counters are where a program wants to hear of it.
    fn plan_irq(&mut self, after: u64) {
        let (across, down) = (self.enable & 0x10 != 0, self.enable & 0x20 != 0);
        self.irq_next = NEVER;
        if !(across || down) || down && self.line != self.times[1] {
            return;
        }
        let at = self.line_start + if across && self.times[0] > 0 { 14 + 4 * self.times[0] as u64 } else { 10 };
        if at > after && (!across || self.times[0] < 340) {
            self.irq_next = at;
        }
    }

    // The registers of the processor's chip.

    fn settle(&mut self) {
        let steps = ((self.now - self.since) / 6).min(self.steps as u64) as u8;
        for _ in 0..steps {
            if self.divides {
                self.shift >>= 1;
                self.quotient <<= 1;
                if self.sum as u32 >= self.shift {
                    self.sum = (self.sum as u32 - self.shift) as u16;
                    self.quotient |= 1;
                }
            } else {
                if self.quotient & 1 != 0 {
                    self.sum = self.sum.wrapping_add(self.shift as u16);
                }
                self.shift <<= 1;
                self.quotient >>= 1;
            }
        }
        self.steps -= steps;
        self.since += 6 * steps as u64;
    }

    /// A register, at 2000 to 5FFF.
    #[inline(never)]
    fn read_port(&mut self, at: u16) -> u8 {
        let open = self.open;
        match at {
            0x2100..=0x213F => {
                if at == 0x2137 {
                    if self.out & 0x80 != 0 {
                        self.ppu.latch(self.dot());
                    }
                    return open;
                }
                if at == 0x213E || at == 0x2138 {
                    self.ppu.sync(self.in_line());
                }
                self.ppu.read(at as u8, open)
            }
            0x2140..=0x217F => self.apu.read(self.now, at as usize & 3),
            0x2180 => {
                let value = self.work[self.work_at as usize & 0x1_FFFF];
                self.work_at = self.work_at.wrapping_add(1) & 0x1_FFFF;
                value
            }
            0x2200..=0x2FFF | 0x3000..=0x37FF | 0x4800..=0x48FF if self.chips.partner.is_some() => self.read_chip(at),
            0x4016 => open & 0xFC | self.ports.0[0].read(),
            // Three lines of the second one are connected to ground.
            0x4017 => open & 0xE0 | 0x1C | self.ports.0[1].read(),
            0x4210 => {
                let flag = core::mem::take(&mut self.nmi_flag);
                (flag as u8) << 7 | open & 0x70 | 2
            }
            0x4211 => {
                let flag = self.irq_at != NEVER;
                self.irq_at = NEVER;
                (flag as u8) << 7 | open & 0x7F
            }
            0x4212 => {
                let c = self.in_line();
                let beside = !(4..1096).contains(&c);
                let begun = self.joypads_until != 0 && self.now < self.joypads_until && self.now + JOYPADS_TAKE >= self.joypads_until;
                (self.in_vblank as u8) << 7 | (beside as u8) << 6 | open & 0x3E | begun as u8
            }
            0x4213 => self.out,
            0x4214..=0x4217 => {
                self.settle();
                let all = [self.quotient, self.sum];
                all[(at as usize - 0x4214) / 2].to_le_bytes()[at as usize & 1]
            }
            0x4218..=0x421F => self.joypads[(at as usize - 0x4218) / 2].to_le_bytes()[at as usize & 1],
            0x4300..=0x437F => {
                let c = &self.channels[at as usize >> 4 & 7];
                match at & 15 {
                    0 => c.how,
                    1 => c.port,
                    2 | 3 => c.from.to_le_bytes()[at as usize & 1],
                    4 => c.bank,
                    5 | 6 => c.count.to_le_bytes()[(at as usize & 15) - 5],
                    7 => c.count_bank,
                    8 | 9 => c.table.to_le_bytes()[at as usize & 1],
                    10 => c.lines,
                    11 | 15 => c.unused,
                    _ => open,
                }
            }
            _ => open,
        }
    }

    #[inline(never)]
    fn write_port(&mut self, at: u16, value: u8) {
        let half = |old: u16, high: bool| if high { old & 0xFF | (value as u16) << 8 } else { old & 0xFF00 | value as u16 };
        match at {
            0x2100..=0x213F => {
                self.ppu.sync(self.in_line());
                self.ppu.write(at as u8, value);
            }
            0x2140..=0x217F => self.apu.write(self.now, at as usize & 3, value),
            0x2180 => {
                self.work[self.work_at as usize & 0x1_FFFF] = value;
                self.work_at = self.work_at.wrapping_add(1) & 0x1_FFFF;
            }
            0x2181 => self.work_at = self.work_at & 0x1_FF00 | value as u32,
            0x2182 => self.work_at = self.work_at & 0x1_00FF | (value as u32) << 8,
            0x2183 => self.work_at = self.work_at & 0xFFFF | (value as u32 & 1) << 16,
            0x2200..=0x2FFF | 0x3000..=0x37FF | 0x4800..=0x48FF => self.write_chip(at, value),
            0x4016 => self.ports.0.iter_mut().for_each(|p| p.strobe(value & 1 != 0)),
            0x4200 => {
                let was = core::mem::replace(&mut self.enable, value);
                if value & !was & 0x80 != 0 && self.nmi_flag {
                    self.nmi_at = self.now;
                }
                if value & 0x30 == 0 {
                    self.irq_at = NEVER;
                }
                self.replan_irq();
            }
            0x4201 => {
                // The line to the counters goes down.
                if self.out & !value & 0x80 != 0 {
                    self.ppu.latch(self.dot());
                }
                self.out = value;
            }
            0x4202 => self.factor = value,
            0x4203 => {
                self.settle();
                (self.sum, self.shift, self.quotient) = (0, value as u32, (value as u16) << 8 | self.factor as u16);
                (self.divides, self.steps, self.since) = (false, 8, self.now);
            }
            0x4204 | 0x4205 => self.dividend = half(self.dividend, at & 1 != 0),
            0x4206 => {
                self.settle();
                (self.sum, self.shift, self.quotient) = (self.dividend, (value as u32) << 16, 0);
                (self.divides, self.steps, self.since) = (true, 16, self.now);
            }
            0x4207..=0x420A => {
                let n = (at as usize - 0x4207) / 2;
                self.times[n] = half(self.times[n], at & 1 == 0) & 0x1FF;
                self.replan_irq();
            }
            0x420B if value != 0 => {
                (self.dma, self.dma_soon, self.event) = (value, 2, 0);
            }
            0x420C => self.hdma = value,
            0x420D => {
                if self.fast != (value & 1 != 0) {
                    self.fast = value & 1 != 0;
                    self.map();
                }
            }
            0x4300..=0x437F => {
                let c = &mut self.channels[at as usize >> 4 & 7];
                match at & 15 {
                    0 => c.how = value,
                    1 => c.port = value,
                    2 | 3 => c.from = half(c.from, at & 1 != 0),
                    4 => c.bank = value,
                    5 | 6 => c.count = half(c.count, at & 1 == 0),
                    7 => c.count_bank = value,
                    8 | 9 => c.table = half(c.table, at & 1 != 0),
                    10 => c.lines = value,
                    11 | 15 => c.unused = value,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn replan_irq(&mut self) {
        self.plan_irq(self.now);
        if self.dma_soon == 0 {
            self.plan();
        }
    }

    // Moving memory.

    /// Reads for a transfer: the registers aren't there for it.
    fn read_a(&mut self, at: u32) -> u8 {
        let page = self.pages[(at >> 13) as usize & 2047];
        let port = at as u16;
        if page.kind != Kind::Ports || matches!(port, 0x4210..=0x421F | 0x3000..=0x37FF | 0x4800..=0x48FF) {
            self.open = self.look(page, at);
        }
        self.open
    }

    fn write_a(&mut self, at: u32, value: u8) {
        let page = self.pages[(at >> 13) as usize & 2047];
        if page.kind != Kind::Ports || matches!(at as u16, 0x3000..=0x37FF) {
            self.put(page, at, value);
        }
    }

    /// One byte between both sides. The console's memory can't be on both.
    #[inline(always)]
    fn move_byte(&mut self, how: u8, at: u32, port: u8) {
        let same = port == 0x80 && self.pages[(at >> 13) as usize & 2047].kind == Kind::Work;
        if how & 0x80 == 0 {
            let value = self.read_a(at);
            if !same {
                self.write_port(0x2100 | port as u16, value);
            }
        } else {
            if !same {
                self.open = self.read_port(0x2100 | port as u16);
            }
            self.write_a(at, self.open);
        }
    }

    fn move_memory(&mut self) {
        let start = self.now;
        self.in_dma = true;
        // On a multiple of eight, and eight more for all and for each.
        self.now = self.now.next_multiple_of(8) + 8;
        for n in 0..8 {
            if self.dma >> n & 1 == 0 {
                continue;
            }
            self.now += 8;
            let c = self.channels[n];
            let unit = UNITS[c.how as usize & 7];
            let step = match c.how >> 3 & 3 { 0 => 1, 2 => 0xFFFF, _ => 0 };
            let unpacks = c.how & 0x80 == 0 && self.chips.partner.as_mut().is_some_and(|p| p.moves(n, (c.bank as u32) << 16 | c.from as u32, &self.cart));
            for i in 0.. {
                self.now += 8;
                if self.now >= self.stage_at.min(self.irq_next) {
                    self.meanwhile();
                    // A table on the same channel ends it.
                    if self.dma >> n & 1 == 0 {
                        break;
                    }
                }
                let c = &mut self.channels[n];
                let (at, port) = ((c.bank as u32) << 16 | c.from as u32, c.port.wrapping_add(unit[i % unit.len()]));
                (c.from, c.count) = (c.from.wrapping_add(step), c.count.wrapping_sub(1));
                let (how, over) = (c.how, c.count == 0);
                if unpacks {
                    self.open = self.chips.partner.as_mut().map_or(0, |p| p.moved(&self.cart));
                    self.write_port(0x2100 | port as u16, self.open);
                } else {
                    self.move_byte(how, at, port);
                }
                if over {
                    break;
                }
            }
            self.dma &= !(1 << n);
        }
        // Back in step with the processor.
        let cycle = (self.now - start).next_multiple_of(8);
        self.now = start + cycle;
        self.in_dma = false;
        self.last = self.now;
        self.meanwhile();
    }

    /// The tables of the picture that begins.
    fn begin_hdma(&mut self) {
        for c in &mut self.channels {
            (c.over, c.now) = (false, false);
        }
        if self.hdma == 0 {
            return;
        }
        self.now += 18;
        self.dma &= !self.hdma;
        for n in (0..8).filter(|n| self.hdma >> n & 1 != 0).collect::<heap::Few>() {
            self.channels[n].table = self.channels[n].from;
            self.channels[n].now = true;
            self.now += 8;
            self.next_entry(n);
        }
    }

    /// Takes how many lines the next one is for, and where its values are.
    fn next_entry(&mut self, n: usize) {
        let byte = |board: &mut Board| {
            let c = &mut board.channels[n];
            let at = (c.bank as u32) << 16 | c.table as u32;
            c.table = c.table.wrapping_add(1);
            board.read_a(at)
        };
        let lines = byte(self);
        self.channels[n].lines = lines;
        if self.channels[n].how & 0x40 != 0 {
            self.now += 16;
            self.channels[n].count = u16::from_le_bytes([byte(self), byte(self)]);
        }
        self.channels[n].over = lines == 0;
    }

    fn run_hdma(&mut self) {
        let active = (0..8).filter(|n| self.hdma >> n & 1 != 0 && !self.channels[*n].over).collect::<heap::Few>();
        if active.is_empty() {
            return;
        }
        self.now += 18;
        self.dma &= !self.hdma;
        for n in active.clone() {
            self.now += 8;
            if !self.channels[n].now {
                continue;
            }
            let how = self.channels[n].how;
            for by in UNITS[how as usize & 7] {
                self.now += 8;
                let c = &mut self.channels[n];
                let port = c.port.wrapping_add(*by);
                let at = if how & 0x40 != 0 {
                    c.count = c.count.wrapping_add(1);
                    (c.count_bank as u32) << 16 | c.count.wrapping_sub(1) as u32
                } else {
                    c.table = c.table.wrapping_add(1);
                    (c.bank as u32) << 16 | c.table.wrapping_sub(1) as u32
                };
                self.move_byte(how, at, port);
            }
        }
        for n in active {
            let c = &mut self.channels[n];
            c.lines = c.lines.wrapping_sub(1);
            c.now = c.lines & 0x80 != 0;
            if c.lines & 0x7F == 0 {
                self.next_entry(n);
                self.channels[n].now = true;
            }
        }
    }

    // Memory.

    #[inline(always)]
    fn look(&mut self, page: Page, at: u32) -> u8 {
        let part = (at & 0x1FFF) as usize;
        match page.kind {
            Kind::Rom => self.cart.rom.get(page.at as usize + part).copied().unwrap_or(self.open),
            Kind::Work => self.work[(page.at as usize + part) & 0x1_FFFF],
            Kind::Nothing => self.open,
            _ => self.look_slow(page, at),
        }
    }

    #[inline(never)]
    fn look_slow(&mut self, page: Page, at: u32) -> u8 {
        let part = (at & 0x1FFF) as usize;
        match page.kind {
            Kind::Save => self.cart.ram.get((page.at as usize + part) & self.cart.ram.len().wrapping_sub(1)).copied().unwrap_or(self.open),
            Kind::Chip => self.chips.read(page.at | part as u32, self.now),
            Kind::Shared => {
                self.chip_up();
                self.chips.partner.as_mut().and_then(|p| p.look(page.at | part as u32, self.in_dma, &self.cart)).unwrap_or(self.open)
            }
            Kind::Vectors => self.chips.partner.as_ref().and_then(|s| s.vector(at)).unwrap_or_else(|| self.cart.rom.get(page.at as usize + part).copied().unwrap_or(0)),
            _ => self.read_port(at as u16),
        }
    }

    #[inline(always)]
    fn put(&mut self, page: Page, at: u32, value: u8) {
        let part = (at & 0x1FFF) as usize;
        match page.kind {
            Kind::Work => self.work[(page.at as usize + part) & 0x1_FFFF] = value,
            Kind::Save => {
                let at = (page.at as usize + part) & self.cart.ram.len().wrapping_sub(1);
                if let Some(byte) = self.cart.ram.get_mut(at) {
                    self.cart.written |= *byte != value;
                    *byte = value;
                }
            }
            Kind::Chip => self.chips.write(page.at | part as u32, value, self.now),
            Kind::Shared => {
                self.chip_up();
                if let Some(partner) = &mut self.chips.partner {
                    partner.put(page.at | part as u32, value, &mut self.cart);
                }
            }
            Kind::Ports => self.write_port(at as u16, value),
            _ => {}
        }
    }

    /// The registers are looked at a bit before a cycle ends.
    #[inline(never)]
    fn at_ports(&mut self, at: u32, value: Option<u8>) -> u8 {
        let clocks = if (0x4000..0x4200).contains(&(at as u16)) { 12 } else { 6 };
        self.last = self.now;
        self.now += clocks - 4;
        if self.now >= self.stage_at.min(self.irq_next) {
            self.meanwhile();
            self.plan();
        }
        let value = match value {
            Some(value) => {
                // Writing counts at the end.
                self.now += 4;
                self.write_port(at as u16, value);
                value
            }
            None => {
                let value = self.read_port(at as u16);
                self.now += 4;
                value
            }
        };
        if self.now >= self.event {
            self.happen();
        }
        value
    }

    /// For whoever looks from outside: only memory, nothing happens.
    pub fn peek(&self, at: u32) -> u8 {
        let page = self.pages[(at >> 13) as usize & 2047];
        let at = page.at as usize + (at & 0x1FFF) as usize;
        match page.kind {
            Kind::Rom | Kind::Vectors => self.cart.rom.get(at).copied().unwrap_or(0),
            Kind::Work => self.work[at & 0x1_FFFF],
            Kind::Save | Kind::Shared => self.cart.ram.get(at & self.cart.ram.len().wrapping_sub(1)).copied().unwrap_or(0),
            _ => 0,
        }
    }

    pub fn poke(&mut self, at: u32, value: u8) {
        let page = self.pages[(at >> 13) as usize & 2047];
        if page.kind == Kind::Shared {
            let at = (page.at as usize + (at & 0x1FFF) as usize) & self.cart.ram.len().wrapping_sub(1);
            if let Some(byte) = self.cart.ram.get_mut(at) {
                *byte = value;
            }
        } else if matches!(page.kind, Kind::Work | Kind::Save) {
            self.put(page, at, value);
        }
    }

    pub fn is_sound(&self) -> bool {
        let line = self.line < 320 && self.now >= self.line_start && self.now - self.line_start < 0x10_0000 && self.stage < 6 && self.stage_at >= self.line_start && self.stage_at - self.line_start < 2000;
        // Nobody has to catch up with hours.
        let soon = self.event <= self.now.max(self.stage_at) && self.irq_next.saturating_add(LATE) > self.now;
        line && soon && self.now < 1 << 50 && self.since <= self.now && self.steps <= 16 && self.dma_soon <= 2 && self.work_at < 0x2_0000 && self.ppu.is_sound() && self.apu.is_sound(self.now) && self.line == self.ppu.line
    }
}

/// A short list of channels without the heap.
mod heap {
    #[derive(Clone, Default)]
    pub struct Few(u8);

    impl FromIterator<usize> for Few {
        fn from_iter<T: IntoIterator<Item = usize>>(all: T) -> Self {
            Few(all.into_iter().fold(0, |bits, n| bits | 1 << n))
        }
    }

    impl Few {
        pub fn is_empty(&self) -> bool {
            self.0 == 0
        }
    }

    impl Iterator for Few {
        type Item = usize;
        fn next(&mut self) -> Option<usize> {
            let n = self.0.trailing_zeros() as usize;
            self.0 &= self.0.wrapping_sub(1);
            (n < 8).then_some(n)
        }
    }
}

impl Bus for Board {
    #[inline(always)]
    fn read(&mut self, at: u32) -> u8 {
        let page = self.pages[(at >> 13) as usize & 2047];
        if page.kind == Kind::Ports {
            self.open = self.at_ports(at, None);
        } else {
            self.tick(page.clocks);
            self.open = self.look(page, at);
        }
        self.open
    }

    #[inline(always)]
    fn write(&mut self, at: u32, value: u8) {
        self.open = value;
        let page = self.pages[(at >> 13) as usize & 2047];
        if page.kind == Kind::Ports {
            self.at_ports(at, Some(value));
        } else {
            self.tick(page.clocks);
            self.put(page, at, value);
        }
    }

    #[inline(always)]
    fn idle(&mut self) {
        self.tick(6);
    }
}
