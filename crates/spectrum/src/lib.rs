//! A ZX Spectrum, 48K or 128K, exact to the clock of its processor: every access is made when it was made then, and waits where the picture's chip
//! kept it waiting. Plain computation: no clock, no files, nothing unsafe.
//!
//! [`ula`] has the times and the picture, [`keys`] the keyboard, [`tape`] the recorder, [`snapshot`] what other emulators have kept. The processor is that of crates/z80, the sound chip of the 128K that of
//! crates/ay.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod keys;
pub mod made;
pub mod snapshot;
mod sound;
mod state;
pub mod tape;
pub mod ula;

use alloc::{sync::Arc, vec::Vec};

use flyback_ay::Psg;
use flyback_z80::{Bus, Z80};

use keys::Matrix;
use snapshot::{RAM, Snapshot};
use sound::Sound;
use state::{Keep, Keeper, kept};
use tape::{Tape, Wave};
use ula::{Screen, Timing, delays, fetched};

pub use ula::{HEIGHT, Model, WIDTH};

/// A bank of memory, and a ROM.
pub const PAGE: usize = 0x4000;
/// The part of a shown bank that is the picture.
const SHOWN: usize = 0x1B00;
/// The sound chip counts once in so many clocks.
const STEP: i32 = 16;
/// Later than anything.
const NEVER: i32 = i32::MAX;

/// Where the ROM's routine for a block of a tape begins, the first bytes of it, and where it ends.
const LOADS: u16 = 0x0556;
const LOADER: [u8; 4] = [0x14, 0x08, 0x15, 0xF3];
const LOADED: u16 = 0x053F;
/// So many looks at the tape in a row, each with one more or less in B, are a program that loads; and it has stopped after so many pictures without them.
const LISTENS: u8 = 10;
const LEFT: u8 = 25;
/// Looks at the keyboard or the tape in a picture: more than that nobody does who doesn't wait for one of them.
const MANY: u32 = 200;

/// Bits of a Kempston joystick.
pub mod stick {
    pub const RIGHT: u8 = 1;
    pub const LEFT: u8 = 2;
    pub const DOWN: u8 = 4;
    pub const UP: u8 = 8;
    pub const FIRE: u8 = 16;
}

/// What is held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hold {
    pub keys: Matrix,
    /// `None`: there is no such joystick.
    pub kempston: Option<u8>,
}

/// What of the tape isn't on it.
#[derive(Clone)]
pub struct Recorder {
    pub plays: bool,
    /// Its line.
    level: bool,
    /// The last look at it: when, and what B was.
    looked: i32,
    b: u8,
    /// Looks in a row that only a program makes that loads, and pictures since there were any.
    row: u8,
    quiet: u8,
    /// All looks in this picture, and the block that it is at the end of which it stops.
    looks: u32,
    ends: u32,
}
kept!(Recorder { plays level looked b row quiet looks ends });

impl Recorder {
    /// Pictures since a program has last listened to the tape.
    pub fn quiet(&self) -> u8 {
        self.quiet
    }
}

impl Default for Recorder {
    fn default() -> Self {
        Self { plays: false, level: false, looked: 0, b: 0, row: 0, quiet: LEFT, looks: 0, ends: 0 }
    }
}

/// All but the processor.
#[derive(Clone)]
pub struct Board {
    model: Model,
    timing: Timing,
    delays: Arc<[u8]>,
    /// One of 16 KB, or two.
    rom: Arc<[u8]>,
    ram: Vec<u8>,
    /// Banks of memory at the four places, of which the first one is a ROM; and who waits there.
    banks: [u8; 4],
    slow: [bool; 4],
    paging: u8,
    /// Clocks since the picture began.
    now: i32,
    pub screen: Screen,
    /// What was last sent to port FE.
    port: u8,
    pub psg: Psg,
    sound: Sound,
    /// When the sound chip's next step is, and the tape's next edge.
    steps_at: i32,
    edge_at: i32,
    heard_at: i32,
    pub tape: Option<Tape>,
    pub recorder: Recorder,
    /// Somebody has looked at the tape in this instruction.
    looks: bool,
    hold: Hold,
    /// Whether the line of the tape says what went out beside it, as the first boards have it.
    issue2: bool,
    /// Pictures since somebody has asked for the Kempston joystick.
    pub stick_asked: u8,
    /// And since a program has looked at the keys by itself, and not the ROM for it.
    pub keys_asked: u8,
}

#[derive(Clone)]
pub struct Spectrum {
    pub cpu: Z80,
    pub board: Board,
    /// The last instruction was one that reads whether interrupts are allowed: one that comes right then makes it say no.
    asked: bool,
    /// Blocks of a tape as the ROM loads them are there at once.
    pub quick: bool,
}

impl Board {
    fn new(model: Model, rom: Arc<[u8]>, issue2: bool) -> Self {
        let timing = model.timing();
        let mut new = Self {
            model, timing, delays: delays(timing), rom, ram: alloc::vec![0; RAM], banks: [0; 4], slow: [false; 4], paging: 0, now: 0, screen: Screen::default(), port: 0, psg: Psg::default(), sound: Sound::new(timing.clock), steps_at: if model == Model::K128 { STEP } else { NEVER }, edge_at: NEVER,
            heard_at: 0, tape: None, recorder: Recorder::default(), looks: false, hold: Hold::default(), issue2, stick_asked: u8::MAX, keys_asked: u8::MAX,
        };
        new.page(0);
        new
    }

    pub fn model(&self) -> Model {
        self.model
    }

    pub fn timing(&self) -> Timing {
        self.timing
    }

    pub fn paging(&self) -> u8 {
        self.paging
    }

    pub fn now(&self) -> i32 {
        self.now
    }

    /// As port 7FFD says.
    fn page(&mut self, value: u8) {
        self.paging = value;
        let top = value & 7;
        self.banks = [value >> 4 & 1, 5, 2, top];
        // On a 48K that is always bank 0.
        self.slow = [false, true, false, top & 1 != 0];
    }

    fn shown(&self) -> usize {
        if self.paging & 8 != 0 { 7 } else { 5 }
    }

    fn draw_to(&mut self, now: i32) {
        let shown = self.shown() * PAGE;
        self.screen.draw_to(self.timing, now, &self.ram[shown..shown + SHOWN]);
    }

    /// Without waiting, and nothing happens.
    #[inline]
    pub fn peek(&self, at: u16) -> u8 {
        let (place, at) = (at as usize >> 14, at as usize & (PAGE - 1));
        let from = (self.banks[place] as usize * PAGE) | at;
        if place == 0 { self.rom.get(from).copied().unwrap_or(0xFF) } else { self.ram[from & (RAM - 1)] }
    }

    pub fn poke(&mut self, at: u16, value: u8) {
        let (place, at) = (at as usize >> 14, at as usize & (PAGE - 1));
        if place > 0 {
            self.ram[((self.banks[place] as usize * PAGE) | at) & (RAM - 1)] = value;
        }
    }

    #[inline(always)]
    fn delay(&mut self) {
        self.now += self.delays.get(self.now as usize).copied().unwrap_or(0) as i32;
    }

    #[inline(always)]
    fn wait(&mut self, at: u16) {
        if self.slow[at as usize >> 14] {
            self.delay();
        }
    }

    /// A port up to the clock in which something happens there, and from it on.
    fn port_begins(&mut self, port: u16) {
        self.wait(port);
        self.now += 1;
        if port & 1 == 0 {
            self.delay();
        }
    }

    fn port_ends(&mut self, port: u16) {
        if port & 1 == 0 || !self.slow[port as usize >> 14] {
            self.now += 3;
            return;
        }
        for _ in 0..3 {
            self.delay();
            self.now += 1;
        }
    }

    /// How loud it is. What goes out at port FE are two bits at one pin, and the voltages there are measured ones of an issue 3; the tape comes in at the same pin.
    fn level(&self) -> i32 {
        const PIN: [i32; 4] = [340, 660, 3560, 3700];
        let tape = self.recorder.plays && self.recorder.level;
        let out = PIN[(self.port >> 3 & 3) as usize] * 5 / 2 + if tape { 1200 } else { 0 };
        out + if self.model == Model::K128 { self.psg.levels().iter().map(|l| sound::LOUD[*l as usize & 15]).sum() } else { 0 }
    }

    /// All that is heard up to now.
    fn hear_to(&mut self, now: i32) {
        loop {
            let next = self.steps_at.min(self.edge_at);
            if next > now {
                break;
            }
            self.sound.pass((next - self.heard_at).max(0) as u32);
            self.heard_at = self.heard_at.max(next);
            if next == self.steps_at {
                self.psg.pass();
                self.steps_at += STEP;
            }
            if next == self.edge_at {
                self.next_edge();
            }
            self.sound.set(self.level());
        }
        self.sound.pass((now - self.heard_at).max(0) as u32);
        self.heard_at = self.heard_at.max(now);
    }

    fn next_edge(&mut self) {
        let model = self.model;
        match self.tape.as_mut().and_then(|t| t.wave(model)) {
            Some(Wave { level, clocks }) => {
                self.recorder.level = level;
                self.edge_at = self.edge_at.saturating_add(clocks.min(1 << 30) as i32);
                if self.recorder.ends != 0 && self.tape.as_ref().is_some_and(|t| t.at.block >= self.recorder.ends) {
                    self.stop();
                }
            }
            None => self.stop(),
        }
    }

    /// Starts the tape where it is.
    pub fn play(&mut self) {
        if !self.recorder.plays && self.tape.as_ref().is_some_and(|t| !t.is_over()) {
            (self.recorder.plays, self.recorder.ends, self.recorder.quiet) = (true, 0, 0);
            self.edge_at = self.now;
        }
    }

    pub fn stop(&mut self) {
        (self.recorder.plays, self.recorder.ends, self.edge_at) = (false, 0, NEVER);
    }

    /// Back to the beginning of the tape.
    pub fn rewind(&mut self) {
        self.stop();
        self.tape.iter_mut().for_each(Tape::rewind);
    }

    /// After an instruction that has looked at the tape: is that somebody who loads?
    fn looked(&mut self, b: u8) {
        self.looks = false;
        let r = &mut self.recorder;
        r.looks += 1;
        let (since, by) = (self.now - r.looked, b.wrapping_sub(r.b));
        (r.looked, r.b) = (self.now, b);
        r.row = if since <= 500 && matches!(by, 1 | 0xFF) { (r.row + 1).min(LISTENS) } else { 0 };
        if r.row == LISTENS {
            (r.quiet, r.ends) = (0, 0);
            self.play();
        }
    }

    /// Nobody listens any more: the tape waits for the next time, and doesn't lose what comes then.
    fn listen(&mut self) {
        let r = &mut self.recorder;
        r.quiet = r.quiet.saturating_add(1);
        if r.plays && r.quiet >= LEFT {
            if r.looks < MANY {
                self.stop();
            } else if r.ends == 0 {
                // Somebody looks all the time, in a way of their own: at the tape or at the keyboard. This block is theirs, but not the next one.
                r.ends = self.tape.as_ref().map_or(1, |t| t.at.block + 1);
            }
        }
        self.recorder.looks = 0;
    }

    fn read_port(&mut self, port: u16) -> u8 {
        // It is taken in the last clock.
        let at = self.now - 1;
        if port & 1 == 0 {
            self.looks = true;
            if self.edge_at <= at {
                self.hear_to(at);
            }
            let high = if self.recorder.plays { self.recorder.level } else { self.port & if self.issue2 { 0x18 } else { 0x10 } != 0 };
            return 0xA0 | (high as u8) << 6 | self.hold.keys.read((port >> 8) as u8);
        }
        if port & 0xE0 == 0 {
            self.stick_asked = 0;
            if let Some(stick) = self.hold.kempston {
                return stick;
            }
        }
        if self.model == Model::K128 && port & 0xC002 == 0xC000 {
            return self.psg.read(0xFF);
        }
        let value = fetched(self.timing, at).map_or(0xFF, |from| self.ram[self.shown() * PAGE + from]);
        // The one for the banks doesn't look whether somebody reads or writes: it takes what is on the bus.
        if self.model == Model::K128 && port & 0x8002 == 0 {
            self.choose_banks(value);
        }
        value
    }

    /// Until somebody locks it.
    fn choose_banks(&mut self, value: u8) {
        if self.paging & 0x20 == 0 {
            if (self.paging ^ value) & 8 != 0 {
                self.draw_to(self.now);
            }
            self.page(value);
        }
    }

    fn write_port(&mut self, port: u16, value: u8) {
        if port & 1 == 0 {
            if (self.port ^ value) & 7 != 0 {
                self.draw_to(self.now);
                self.screen.border = value & 7;
            }
            if (self.port ^ value) & 0x18 != 0 {
                self.hear_to(self.now);
                self.port = value;
                self.sound.set(self.level());
            }
            self.port = value;
        }
        if self.model == Model::K48 || port & 2 != 0 {
            return;
        }
        match port >> 14 {
            0 | 1 => self.choose_banks(value),
            3 => self.psg.choose(value),
            2 => {
                self.hear_to(self.now);
                self.psg.write(value);
                self.sound.set(self.level());
            }
            _ => {}
        }
    }
}

/// Not inline, where the instructions have them in hundreds of places.
impl Bus for Board {
    #[inline(never)]
    fn read(&mut self, at: u16) -> u8 {
        self.wait(at);
        self.now += 3;
        self.peek(at)
    }

    #[inline(never)]
    fn write(&mut self, at: u16, value: u8) {
        self.wait(at);
        let (place, within) = (at as usize >> 14, at as usize & (PAGE - 1));
        if place > 0 {
            let bank = self.banks[place] as usize;
            if within < SHOWN && self.shown() == bank {
                // It is there before the next byte is fetched, and after the last one.
                self.draw_to(self.now + 2);
            }
            self.ram[((bank * PAGE) | within) & (RAM - 1)] = value;
        }
        self.now += 3;
    }

    #[inline(never)]
    fn fetch(&mut self, at: u16) -> u8 {
        self.wait(at);
        self.now += 4;
        self.peek(at)
    }

    #[inline(never)]
    fn idle(&mut self, at: u16, clocks: u32) {
        if !self.slow[at as usize >> 14] {
            self.now += clocks as i32;
            return;
        }
        // In each of them it may be stopped.
        for _ in 0..clocks {
            self.delay();
            self.now += 1;
        }
    }

    fn halt(&mut self, at: u16) {
        self.wait(at);
        self.now += 4;
    }

    #[inline(never)]
    fn input(&mut self, port: u16) -> u8 {
        self.port_begins(port);
        self.port_ends(port);
        self.read_port(port)
    }

    #[inline(never)]
    fn output(&mut self, port: u16, value: u8) {
        self.port_begins(port);
        self.write_port(port, value);
        self.port_ends(port);
    }
}

impl Spectrum {
    /// Switches it on. `rom`: 16 KB for a 48K, 32 KB for a 128K, the one that it begins with first.
    pub fn new(model: Model, rom: Arc<[u8]>, issue2: bool) -> Self {
        Self { cpu: Z80 { sp: 0xFFFF, ..Z80::new() }, board: Board::new(model, rom, issue2), asked: false, quick: false }.switched_on()
    }

    fn switched_on(mut self) -> Self {
        self.cpu.reset();
        self
    }

    /// One that goes on as this one was.
    pub fn of(snapshot: &Snapshot, rom: Arc<[u8]>) -> Self {
        let mut new = Self::new(snapshot.model, rom, snapshot.issue2);
        new.cpu = snapshot.cpu.clone();
        let board = &mut new.board;
        board.ram.copy_from_slice(&snapshot.ram);
        // Of a 48K nothing is paged.
        board.page(if snapshot.model == Model::K128 { snapshot.paging } else { 0 });
        board.screen.border = snapshot.border & 7;
        board.port = snapshot.border & 7;
        if let Some((registers, chosen)) = &snapshot.sound {
            for (i, v) in registers.iter().enumerate() {
                board.psg.choose(i as u8);
                board.psg.write(*v);
            }
            board.psg.choose(*chosen);
        }
        board.now = snapshot.now.clamp(0, board.timing.picture() - 1);
        (board.heard_at, board.recorder.looked) = (board.now, board.now);
        if snapshot.model == Model::K128 {
            board.steps_at = board.now + STEP;
        }
        new
    }

    pub fn hold(&mut self, hold: Hold) {
        self.board.hold = hold;
    }

    pub fn set_sound_rate(&mut self, rate: u32) {
        self.board.sound.set_rate(rate);
    }

    fn step(&mut self) {
        if self.cpu.pc == LOADS && self.quick && self.loads_at_once() {
            return;
        }
        self.cpu.step(&mut self.board);
        if self.board.looks {
            if self.cpu.pc >= PAGE as u16 {
                self.board.keys_asked = 0;
            }
            let b = self.cpu.r[0];
            self.board.looked(b);
        }
    }

    /// Up to the end of the picture, which is in [`Screen::dots`] then.
    pub fn run_picture(&mut self, sound: &mut Vec<[i16; 2]>) {
        let Timing { asks, .. } = self.board.timing;
        let end = self.board.timing.picture();
        let mut before = self.cpu.pc;
        if self.board.now < asks {
            let mut asked = self.asked;
            while self.board.now < asks {
                if self.cpu.interrupt(&mut self.board, 0xFF).is_some() {
                    self.cpu.f &= if asked { !flyback_z80::P } else { 0xFF };
                }
                before = self.cpu.pc;
                self.step();
                asked = self.is_asking(before);
            }
        }
        while self.board.now < end {
            before = self.cpu.pc;
            self.step();
        }
        self.asked = self.is_asking(before);
        let board = &mut self.board;
        board.draw_to(end);
        board.hear_to(board.now);
        // The next one begins: all that is counted from its beginning is that much nearer.
        board.now -= end;
        board.heard_at -= end;
        board.recorder.looked = (board.recorder.looked - end).max(-end);
        for at in [&mut board.steps_at, &mut board.edge_at] {
            if *at != NEVER {
                *at -= end;
            }
        }
        board.screen.next();
        board.stick_asked = board.stick_asked.saturating_add(1);
        board.keys_asked = board.keys_asked.saturating_add(1);
        board.listen();
        board.sound.take(sound);
    }

    /// LD A,I and LD A,R.
    fn is_asking(&self, at: u16) -> bool {
        self.board.peek(at) == 0xED && matches!(self.board.peek(at.wrapping_add(1)), 0x57 | 0x5F)
    }

    /// The ROM wants a block, and the next one on the tape is as the ROM writes them: it gets it. What it does with it is what the ROM does.
    fn loads_at_once(&mut self) -> bool {
        let board = &mut self.board;
        if LOADER.iter().zip(LOADS..).any(|(want, at)| board.peek(at) != *want) || board.recorder.plays {
            return false;
        }
        let model = board.model;
        let Some(block) = board.tape.as_mut().and_then(|t| t.whole_block(model)).map(Vec::from) else { return false };
        let cpu = &mut self.cpu;
        let (flag, loads, mut left, mut sum) = (cpu.a, cpu.f & flyback_z80::C != 0, cpu.pair(2), 0);
        // What the ROM leaves in A and the flags: of an XOR that isn't 0, of the time that is up, or of the sum compared with 1, which only 0 is below.
        let differs = |by: u8| (by, by & 0xA8 | if by.count_ones().is_multiple_of(2) { flyback_z80::P } else { 0 });
        const LATE: (u8, u8) = (0, 0x50);
        let mut is_first = true;
        let mut bytes = block.iter().copied();
        (cpu.a, cpu.f) = loop {
            let Some(b) = bytes.next() else { break LATE };
            sum ^= b;
            if left == 0 {
                let less = sum.wrapping_sub(1);
                let flag = |is: bool, bit: u8| if is { bit } else { 0 };
                break (sum, less & 0x80 | flag(less == 0, 0x40) | flag(sum & 15 == 0, 0x10) | flag(sum == 0x80, flyback_z80::P) | 2 | flag(sum == 0, flyback_z80::C));
            }
            if is_first {
                is_first = false;
                if b != flag {
                    break differs(b ^ flag);
                }
                continue;
            }
            if loads {
                board.poke(cpu.ix, b);
            } else if board.peek(cpu.ix) != b {
                break differs(board.peek(cpu.ix) ^ b);
            }
            (left, cpu.ix) = (left - 1, cpu.ix.wrapping_add(1));
        };
        cpu.set_pair(2, left);
        cpu.r[4] = sum;
        cpu.pc = LOADED;
        true
    }

    /// Between two pictures. `whole`: with the last picture, which the next one covers.
    pub fn save(&mut self, out: &mut Vec<u8>, whole: bool) {
        let mut k = Keeper::Out(core::mem::take(out));
        self.keep(&mut k);
        if whole {
            k.bytes(&mut self.board.screen.dots);
        }
        if let Keeper::Out(all) = k {
            *out = all;
        }
    }

    /// Goes on from there. False: this is no state of it, and it is no machine any more.
    pub fn restore(&mut self, state: &[u8], whole: bool) -> bool {
        let mut k = Keeper::In { rest: state, bad: false };
        self.keep(&mut k);
        if whole {
            k.bytes(&mut self.board.screen.dots);
        }
        let Keeper::In { rest, bad } = k else { return false };
        let board = &mut self.board;
        let paging = board.paging;
        board.page(if board.model == Model::K128 { paging } else { 0 });
        rest.is_empty() && !bad && board.check()
    }
}

impl Board {
    /// Anybody may have written the state.
    fn check(&self) -> bool {
        let end = self.timing.picture();
        let near = |at: i32| (-end..end).contains(&at);
        let is_step = if self.model == Model::K128 { (0..=self.now + STEP).contains(&self.steps_at) } else { self.steps_at == NEVER };
        (0..end).contains(&self.now) && near(self.heard_at) && self.heard_at <= self.now && is_step && self.edge_at >= 0 && near(self.recorder.looked) && (!self.recorder.plays || self.tape.is_some()) && self.screen.is_possible() && self.tape.as_ref().is_none_or(Tape::check)
    }
}

impl Keep for Spectrum {
    fn keep(&mut self, k: &mut Keeper) {
        // What is held is said anew before every picture, and how fast tapes load is a setting.
        let Self { cpu, board, asked, quick: _ } = self;
        let Board { model, timing: _, delays: _, rom: _, ram, banks: _, slow: _, paging, now, screen, port, psg, sound, steps_at, edge_at, heard_at, tape, recorder, looks: _, hold: _, issue2: _, stick_asked, keys_asked } = board;
        let mut bytes = cpu.to_bytes();
        k.bytes(&mut bytes);
        *cpu = Z80::from_bytes(&bytes);
        k.refuse_if(cpu.mode > 2);
        asked.keep(k);
        // First what is small and changes, then the memory: so that it is at the same place each time.
        let mut bytes = psg.to_bytes();
        k.bytes(&mut bytes);
        match Psg::from_bytes(&bytes) {
            Some(new) => *psg = new,
            None => k.refuse_if(true),
        }
        sound.keep(k);
        paging.keep(k);
        now.keep(k);
        port.keep(k);
        [steps_at, edge_at, heard_at].into_iter().for_each(|at| at.keep(k));
        [stick_asked, keys_asked].into_iter().for_each(|n| n.keep(k));
        screen.border.keep(k);
        screen.pictures.keep(k);
        recorder.keep(k);
        tape.iter_mut().for_each(|t| t.keep(k));
        for bank in if *model == Model::K48 { &[5, 2, 0][..] } else { &[0, 1, 2, 3, 4, 5, 6, 7] } {
            k.bytes(&mut ram[bank * PAGE..][..PAGE]);
        }
    }
}
