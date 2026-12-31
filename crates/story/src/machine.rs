//! The Z-machine: its instructions, variables and calls.

use crate::{
    Fault, Screen, Snapshot,
    memory::{CHILD, FLAGS1, FLAGS2, Memory, PARENT, SIBLING, TERMINATORS},
};
use alloc::{collections::VecDeque, format, string::String, vec::Vec};

/// Words on the stack, with the values of all routines that aren't done yet, and how many of those there may be.
const MOST_WORDS: usize = 60_000;
const MOST_CALLS: usize = 8_000;
/// Bytes of the states for `undo` that a story keeps by itself.
const MOST_UNDO: usize = 1 << 20;
const MOST_STATES: usize = 32;
/// Tables within tables that a text can be written into.
const MOST_TABLES: usize = 16;
/// Letters that one instruction may draw.
const MOST_MOVED: u32 = 0x4000;
/// What an instruction costs that copies the whole memory.
const COPY: i32 = 2000;
/// And one that goes over the screen.
const DRAW: i32 = 200;

/// Bits of the flags.
const NO_STATUS: u8 = 0x10;
const CAN_SPLIT: u8 = 0x20;
const VARIABLE: u8 = 0x40;
const HAS_COLOURS: u8 = 0x01;
/// Bold, underlined, of one width.
const HAS_STYLES: u8 = 0x04 | 0x08 | 0x10;
const HAS_TIME: u8 = 0x80;
const BY_CLOCK: u8 = 0x02;
/// Transcript, and only letters of one width: these two stay as they are when a state is loaded.
const OURS: u16 = 0x03;
/// Pictures, mouse, sounds, menus: there are none.
const MISSING: u16 = 0x08 | 0x20 | 0x80 | 0x100;

/// Why `Machine::run` has come back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// It did as much as it may.
    Fuel,
    /// More was said than fits on the screen: a person has to read first.
    More,
    /// `Machine::line`, with so many letters at most; `begun`: some are there already. `tenths` of a second until `Machine::tick`, 0: never.
    Line { most: usize, begun: String, tenths: u16 },
    /// `Machine::key`
    Key { tenths: u16 },
    /// This is to be stored: `Machine::saved`.
    Save(Vec<u8>),
    /// `Machine::load`
    Load,
    /// The story has ended.
    Over,
    Broken(Fault),
}

/// What comes back to a routine that has called another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Where it goes on.
    pub back: u32,
    /// Where its own values begin on the stack: `locals` of them.
    pub base: u32,
    pub locals: u8,
    /// How many of them were given.
    pub given: u8,
    pub then: Then,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// The result goes to this variable.
    Store(u8),
    Nothing,
    /// It was called while somebody types: the result says whether that is over.
    Interrupt,
}

#[derive(Clone, Debug)]
enum Waits {
    Line { text: u32, parsed: u32, most: usize, tenths: u16, routine: u16, store: Option<u8> },
    Key { tenths: u16, routine: u16, store: u8 },
    /// `program` stays in front of where the answer goes.
    Save,
    Load,
}

pub struct Machine {
    pub memory: Memory,
    pub screen: Screen,
    stack: Vec<u16>,
    frames: Vec<Frame>,
    program: u32,
    /// Where the instruction began, and what it took from the stack: a state while somebody types begins with asking again.
    began: u32,
    taken: Vec<u16>,
    waits: Option<Waits>,
    /// How often a line or a key was asked for.
    asked: u32,
    interrupted: bool,
    fuel: i32,
    stop: Option<Stop>,
    undo: VecDeque<Snapshot>,
    /// Where texts go instead of to the screen: the table, and how many letters it has.
    tables: Vec<(u32, u16)>,
    says: bool,
    random: u32,
    /// The numbers aren't by chance: a story is tested.
    fixed: bool,
    /// Sounds that nobody has heard yet: high ones and low ones.
    bleeps: Vec<bool>,
    letters: Vec<u16>,
    colours: bool,
}

impl Machine {
    /// `seed`: any number, which chance begins with. `colours`: whether the story may have its own.
    pub fn new(file: Vec<u8>, columns: usize, rows: usize, seed: u32, colours: bool) -> Result<Self, Fault> {
        let memory = Memory::new(file)?;
        let screen = Screen::new(columns, rows, memory.version);
        let mut machine = Self {
            memory, screen, stack: Vec::new(), frames: Vec::new(), program: 0, began: 0, taken: Vec::new(), waits: None, asked: 0, interrupted: false, fuel: 0, stop: None, undo: VecDeque::new(), tables: Vec::new(), says: true,
            random: seed | 1, fixed: false, bleeps: Vec::new(), letters: Vec::new(), colours,
        };
        machine.begin();
        Ok(machine)
    }

    /// From the beginning.
    fn begin(&mut self) {
        let kept = self.memory.word(FLAGS2).unwrap_or(0) & OURS;
        self.memory.begin_anew();
        self.keep_flags(kept);
        self.stack.clear();
        self.frames.clear();
        self.frames.push(Frame { back: 0, base: 0, locals: 0, given: 0, then: Then::Nothing });
        self.program = self.memory.start();
        (self.waits, self.interrupted, self.says) = (None, false, true);
        self.tables.clear();
        self.screen.reset();
        self.tell_header();
    }

    fn keep_flags(&mut self, kept: u16) {
        let now = self.memory.word(FLAGS2).unwrap_or(0);
        let _ = self.memory.set_word(FLAGS2, now & !OURS | kept);
    }

    /// Writes into the header what can be done here. All of it is in the part that can be changed.
    fn tell_header(&mut self) {
        let version = self.memory.version;
        let flags = self.memory.byte(FLAGS1).unwrap_or(0);
        let flags = match version {
            1..=3 => flags & !(NO_STATUS | VARIABLE | 0x08) | CAN_SPLIT,
            _ => flags & !0x23 | HAS_STYLES | HAS_TIME | if version >= 5 && self.colours { HAS_COLOURS } else { 0 },
        };
        let _ = self.memory.set_byte(FLAGS1, flags);
        let second = self.memory.word(FLAGS2).unwrap_or(0);
        let _ = self.memory.set_word(FLAGS2, second & !MISSING);
        let mut bytes: Vec<(u32, u8)> = Vec::from([(0x32, 1), (0x33, 1)]);
        if version >= 4 {
            let (columns, rows) = (self.screen.columns().min(255) as u8, self.screen.rows().min(254) as u8);
            // As others say on a terminal: the 20 of DEC, in whose version nobody expects the letters of a PC.
            bytes.extend([(0x1E, 1), (0x1F, b'B'), (0x20, rows), (0x21, columns)]);
            if version >= 5 {
                // One unit is a letter. White on black.
                bytes.extend([(0x22, 0), (0x23, columns), (0x24, 0), (0x25, rows), (0x26, 1), (0x27, 1), (0x2C, 2), (0x2D, 9)]);
            }
        }
        for (at, value) in bytes {
            let _ = self.memory.set_byte(at, value);
        }
        self.memory.set_extension(4, 0);
        self.memory.set_extension(5, 0x7FFF);
        self.memory.set_extension(6, 0);
    }

    /// The screen has another size now.
    pub fn resize(&mut self, columns: usize, rows: usize) {
        if (columns, rows) != (self.screen.columns(), self.screen.rows()) {
            self.screen.resize(columns, rows);
            self.tell_header();
        }
    }

    pub fn set_colours(&mut self, colours: bool) {
        self.colours = colours;
        self.tell_header();
    }

    /// Another number for every line or key that is asked for: after `tick` it may be the same one or the next.
    pub fn asked(&self) -> u32 {
        self.asked
    }

    /// Whether it asks for a line or a key right now, be it that a routine runs in between.
    pub fn is_asking(&self) -> bool {
        matches!(self.waits, Some(Waits::Line { .. } | Waits::Key { .. }))
    }

    /// The sounds since the last call: `true` a high one.
    pub fn bleeps(&mut self) -> Vec<bool> {
        core::mem::take(&mut self.bleeps)
    }

    /// Goes on for so many instructions, or until it wants something. The same `Stop` comes again until that is done.
    pub fn run(&mut self, fuel: u32) -> Stop {
        self.fuel = fuel as i32;
        loop {
            if let Some(stop) = &self.stop {
                return stop.clone();
            }
            if self.screen.is_full() {
                return Stop::More;
            }
            if let Some(waits) = self.waits.as_ref().filter(|_| !self.interrupted) {
                match waits {
                    Waits::Line { text, most, tenths, .. } => return Stop::Line { most: *most, begun: self.begun(*text), tenths: *tenths },
                    Waits::Key { tenths, .. } => return Stop::Key { tenths: *tenths },
                    Waits::Load => return Stop::Load,
                    Waits::Save => {
                        let state = self.snapshot(self.program).pack(&self.memory, &[]);
                        return Stop::Save(state);
                    }
                }
            }
            if self.fuel <= 0 {
                return Stop::Fuel;
            }
            self.fuel -= 1;
            let done = self.step();
            self.fuel -= self.memory.effort() as i32;
            if let Err(fault) = done {
                self.stop = Some(Stop::Broken(fault));
            }
        }
    }

    fn snapshot(&self, program: u32) -> Snapshot {
        Snapshot { memory: self.memory.changed().0.to_vec(), stack: self.stack.clone(), frames: self.frames.clone(), program }
    }

    /// The state while somebody types: from there it asks for the same once more. `None`: nobody does, or not only that.
    pub fn here(&self) -> Option<Snapshot> {
        matches!(self.waits, Some(Waits::Line { .. } | Waits::Key { .. })).then_some(())?;
        if self.interrupted || self.stop.is_some() || !self.tables.is_empty() {
            return None;
        }
        let mut all = self.snapshot(self.began);
        all.stack.extend(self.taken.iter().rev());
        Some(all)
    }

    /// Back to a state of this story. The screen stays as it is.
    pub fn go_to(&mut self, state: &Snapshot) -> bool {
        let kept = self.memory.word(FLAGS2).unwrap_or(0) & OURS;
        if !state.is_whole(&self.memory) || !self.memory.set_changed(&state.memory) {
            return false;
        }
        self.keep_flags(kept);
        self.tell_header();
        self.stack.clone_from(&state.stack);
        self.frames.clone_from(&state.frames);
        self.program = state.program;
        (self.waits, self.interrupted, self.stop) = (None, false, None);
        self.tables.clear();
        true
    }

    // What somebody answers.

    fn begun(&self, text: u32) -> String {
        if self.memory.version < 5 {
            return String::new();
        }
        let count = self.memory.byte(text + 1).unwrap_or(0) as u32;
        (0..count).filter_map(|i| self.memory.byte(text + 2 + i).ok()).filter_map(|c| self.memory.unicode(c.into())).filter(|c| *c != '\n').collect()
    }

    /// Whether a line ends with this key, by its code: Enter always does.
    pub fn ends_line(&self, code: u8) -> bool {
        if code == 13 {
            return true;
        }
        let table = if self.memory.version >= 5 { self.memory.word(TERMINATORS).unwrap_or(0) as u32 } else { 0 };
        let of_function = matches!(code, 129..=154 | 252..=254);
        table != 0 && of_function && (0..32).map_while(|i| self.memory.byte(table + i).ok().filter(|b| *b != 0)).any(|b| b == code || b == 255)
    }

    /// What was typed, and the code of the key that ended it.
    pub fn line(&mut self, typed: &str, end: u8) {
        if let Some(Waits::Line { .. }) = self.waits
            && let Err(fault) = self.put_line(typed, end)
        {
            self.stop = Some(Stop::Broken(fault));
        }
    }

    fn put_line(&mut self, typed: &str, end: u8) -> Result<(), Fault> {
        let Some(Waits::Line { text, parsed, most, store, .. }) = self.waits.take() else { return Ok(()) };
        let codes: Vec<u8> = typed.chars().filter_map(|c| self.memory.code(c)).filter(|c| *c >= 32).map(|c| self.memory.small(c as u8)).take(most).collect();
        let first = if self.memory.version >= 5 { 2 } else { 1 };
        for (i, c) in codes.iter().enumerate() {
            self.memory.set_byte(text + first + i as u32, *c)?;
        }
        if self.memory.version >= 5 {
            self.memory.set_byte(text + 1, codes.len() as u8)?;
        } else {
            self.memory.set_byte(text + 1 + codes.len() as u32, 0)?;
        }
        if parsed != 0 && end != 0 {
            self.memory.tokenise(&codes, first, parsed, self.memory.dictionary(), false)?;
        }
        store.map_or(Ok(()), |to| self.set(to, end.into()))
    }

    /// The code of a key for `Stop::Key`.
    pub fn key(&mut self, code: u16) {
        if let Some(Waits::Key { store, .. }) = self.waits {
            self.waits = None;
            if let Err(fault) = self.set(store, code) {
                self.stop = Some(Stop::Broken(fault));
            }
        }
    }

    /// The time is over that a line or a key had: the story has something to do. `typed`: what is there of the line.
    pub fn tick(&mut self, typed: &str) {
        let (Some(Waits::Line { routine, .. } | Waits::Key { routine, .. }), false) = (&self.waits, self.interrupted) else { return };
        let routine = *routine;
        if let Some(Waits::Line { text, most, .. }) = self.waits
            && self.memory.version >= 5
        {
            // The routine may look at it.
            let codes: Vec<u8> = typed.chars().filter_map(|c| self.memory.code(c)).filter(|c| *c >= 32).map(|c| c as u8).take(most).collect();
            let _ = self.memory.set_byte(text + 1, codes.len() as u8);
            codes.iter().enumerate().for_each(|(i, c)| _ = self.memory.set_byte(text + 2 + i as u32, *c));
        }
        self.interrupted = true;
        if let Err(fault) = self.call(routine, &[], Then::Interrupt) {
            self.stop = Some(Stop::Broken(fault));
        }
    }

    fn after_tick(&mut self, ends: bool) -> Result<(), Fault> {
        self.interrupted = false;
        if !ends {
            return Ok(());
        }
        match self.waits {
            Some(Waits::Line { text, .. }) => {
                let typed = self.begun(text);
                typed.chars().for_each(|c| self.screen.put(c));
                self.put_line(&typed, 0)
            }
            _ => {
                self.key(0);
                Ok(())
            }
        }
    }

    /// Whether the state is stored that `Stop::Save` had.
    pub fn saved(&mut self, done: bool) {
        if let Some(Waits::Save) = self.waits {
            self.waits = None;
            self.answer(done as u16);
        }
    }

    /// The state that `Stop::Load` wants. `None`: there is none. `false`: it isn't one of this story, or damaged, and the story goes on where it was.
    pub fn load(&mut self, state: Option<&Snapshot>) -> bool {
        let Some(Waits::Load) = self.waits else { return false };
        self.waits = None;
        let done = state.is_some_and(|s| self.go_to(s));
        if done {
            self.screen.split(0);
        }
        self.answer(if done { 2 } else { 0 });
        done
    }

    /// The result of saving or loading: up to version 3 the way that is taken.
    fn answer(&mut self, value: u16) {
        let done = if self.memory.version <= 3 { self.branch(value != 0) } else { self.store(value) };
        if let Err(fault) = done {
            self.stop = Some(Stop::Broken(fault));
        }
    }

    // Values.

    fn next(&mut self) -> Result<u8, Fault> {
        let byte = self.memory.byte(self.program)?;
        self.program += 1;
        Ok(byte)
    }

    fn next_word(&mut self) -> Result<u16, Fault> {
        Ok(u16::from_be_bytes([self.next()?, self.next()?]))
    }

    fn frame(&self) -> Frame {
        self.frames.last().copied().unwrap_or(Frame { back: 0, base: 0, locals: 0, given: 0, then: Then::Nothing })
    }

    fn push(&mut self, value: u16) -> Result<(), Fault> {
        if self.stack.len() >= MOST_WORDS {
            return Err(Fault::Stack(self.began));
        }
        self.stack.push(value);
        Ok(())
    }

    fn pop(&mut self) -> Result<u16, Fault> {
        let frame = self.frame();
        if self.stack.len() <= frame.base as usize + frame.locals as usize {
            return Err(Fault::Stack(self.began));
        }
        self.stack.pop().ok_or(Fault::Stack(self.began))
    }

    fn local(&mut self, n: u8) -> Result<&mut u16, Fault> {
        let (frame, at) = (self.frame(), self.began);
        if n > frame.locals {
            return Err(Fault::Stack(at));
        }
        self.stack.get_mut(frame.base as usize + n as usize - 1).ok_or(Fault::Stack(at))
    }

    fn get(&mut self, variable: u8) -> Result<u16, Fault> {
        match variable {
            0 => self.pop(),
            1..=15 => self.local(variable).map(|v| *v),
            _ => self.memory.global(variable - 16),
        }
    }

    fn set(&mut self, variable: u8, value: u16) -> Result<(), Fault> {
        match variable {
            0 => self.push(value),
            1..=15 => {
                *self.local(variable)? = value;
                Ok(())
            }
            _ => self.memory.set_global(variable - 16, value),
        }
    }

    /// The same by an instruction that names the variable: of the stack it is the value on top, which stays there.
    fn look(&mut self, variable: u16) -> Result<u16, Fault> {
        let variable = variable as u8;
        let value = self.get(variable)?;
        if variable == 0 {
            self.push(value)?;
        }
        Ok(value)
    }

    fn change(&mut self, variable: u16, value: u16) -> Result<(), Fault> {
        let variable = variable as u8;
        if variable == 0 {
            self.pop()?;
        }
        self.set(variable, value)
    }

    /// The result of an instruction.
    fn store(&mut self, value: u16) -> Result<(), Fault> {
        let to = self.next()?;
        self.set(to, value)
    }

    fn branch(&mut self, is_so: bool) -> Result<(), Fault> {
        let first = self.next()?;
        let offset = if first & 0x40 != 0 {
            (first & 0x3F) as i32
        } else {
            let all = (first as u16 & 0x3F) << 8 | self.next()? as u16;
            // 14 bits with a sign.
            ((all << 2) as i16 >> 2) as i32
        };
        if is_so != (first & 0x80 != 0) {
            return Ok(());
        }
        match offset {
            0 | 1 => self.give_back(offset as u16),
            _ => {
                self.program = self.program.wrapping_add_signed(offset - 2);
                Ok(())
            }
        }
    }

    fn call(&mut self, routine: u16, values: &[u16], then: Then) -> Result<(), Fault> {
        if routine == 0 {
            return self.finish(then, 0);
        }
        if self.frames.len() >= MOST_CALLS {
            return Err(Fault::Stack(self.began));
        }
        let back = self.program;
        self.program = self.memory.routine(routine);
        let locals = self.next()?;
        if locals > 15 {
            return Err(Fault::Instruction(locals, self.program - 1));
        }
        let base = self.stack.len() as u32;
        for i in 0..locals as usize {
            let first = if self.memory.version <= 4 { self.next_word()? } else { 0 };
            self.push(values.get(i).copied().unwrap_or(first))?;
        }
        self.frames.push(Frame { back, base, locals, given: values.len() as u8, then });
        Ok(())
    }

    /// The end of a routine.
    fn give_back(&mut self, value: u16) -> Result<(), Fault> {
        if self.frames.len() <= 1 {
            // Nobody has called the first one.
            return Err(Fault::Stack(self.began));
        }
        let frame = self.frame();
        self.frames.pop();
        self.stack.truncate(frame.base as usize);
        self.program = frame.back;
        self.finish(frame.then, value)
    }

    fn finish(&mut self, then: Then, value: u16) -> Result<(), Fault> {
        match then {
            Then::Store(to) => self.set(to, value),
            Then::Nothing => Ok(()),
            Then::Interrupt => self.after_tick(value != 0),
        }
    }

    // What it says.

    fn say(&mut self, code: u16) -> Result<(), Fault> {
        if code == 0 {
            return Ok(());
        }
        if let Some((table, count)) = self.tables.last_mut() {
            let at = *table + 2 + *count as u32;
            *count = count.saturating_add(1);
            return self.memory.set_byte(at, code as u8);
        }
        if self.says && let Some(letter) = self.memory.unicode(code) {
            self.screen.put(letter);
        }
        Ok(())
    }

    fn say_all(&mut self, letters: &[u16]) -> Result<(), Fault> {
        self.fuel -= letters.len() as i32 / 4;
        letters.iter().try_for_each(|c| self.say(*c))
    }

    fn say_text(&mut self, at: u32) -> Result<u32, Fault> {
        let mut letters = core::mem::take(&mut self.letters);
        letters.clear();
        let end = self.memory.text(at, &mut letters);
        let said = end.and_then(|end| self.say_all(&letters).map(|()| end));
        self.letters = letters;
        said
    }

    fn say_number(&mut self, value: u16) -> Result<(), Fault> {
        format!("{}", value as i16).bytes().try_for_each(|b| self.say(b.into()))
    }

    /// The line at the top that stories up to version 3 leave to whoever runs them.
    fn show_status(&mut self) {
        if self.memory.version > 3 {
            return;
        }
        self.fuel -= DRAW;
        let global = |n| self.memory.global(n).unwrap_or(0);
        let (place, a, b) = (global(0), global(1), global(2));
        let mut letters = Vec::new();
        let _ = self.memory.name(place, &mut letters);
        letters.truncate(200);
        let place = self.memory.string_of(&letters);
        let by_clock = self.memory.version == 3 && self.memory.byte(FLAGS1).unwrap_or(0) & BY_CLOCK != 0;
        let (long, short) = if by_clock {
            let hour = match a % 12 {
                0 => 12,
                h => h,
            };
            let time = format!("{hour}:{:02} {}", b % 60, if a % 24 >= 12 { "PM" } else { "AM" });
            (format!("Time: {time}"), time)
        } else {
            (format!("Score: {}  Moves: {b}", a as i16), format!("{}/{b}", a as i16))
        };
        self.screen.set_status(place, long, short);
    }

    fn chance(&mut self, range: i16) -> u16 {
        if range <= 0 {
            // The same numbers each time for whoever says a number, new ones for 0.
            self.fixed = range != 0;
            self.random = if self.fixed { range.unsigned_abs() as u32 | 0x5A_0000 } else { self.random | 1 };
            return 0;
        }
        self.stir();
        ((self.random >> 8) % range as u32) as u16 + 1
    }

    fn stir(&mut self) {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
    }

    /// When a person does something is the best chance there is.
    pub fn stir_with(&mut self, number: u32) {
        if !self.fixed {
            self.random = (self.random ^ number).max(1);
            self.stir();
        }
    }

    // Instructions.

    fn operand(&mut self, kind: u8) -> Result<u16, Fault> {
        match kind {
            0 => self.next_word(),
            1 => self.next().map(u16::from),
            _ => {
                let variable = self.next()?;
                let value = self.get(variable)?;
                if variable == 0 {
                    self.taken.push(value);
                }
                Ok(value)
            }
        }
    }

    fn step(&mut self) -> Result<(), Fault> {
        self.began = self.program;
        self.taken.clear();
        let op = self.next()?;
        let mut o = Operands { all: [0; 8], count: 0 };
        let version = self.memory.version;
        match op {
            0xBE if version >= 5 => {
                let op = self.next()?;
                self.operands(1, &mut o)?;
                self.extended(op, &o)
            }
            0x00..=0x7F => {
                o.all[0] = self.operand(if op & 0x40 == 0 { 1 } else { 2 })?;
                o.all[1] = self.operand(if op & 0x20 == 0 { 1 } else { 2 })?;
                o.count = 2;
                self.with_two(op & 0x1F, &o)
            }
            0x80..=0xAF => {
                o.all[0] = self.operand(op >> 4 & 3)?;
                o.count = 1;
                self.with_one(op & 0xF, o.all[0])
            }
            0xB0..=0xBF => self.alone(op & 0xF),
            _ => {
                self.operands(if matches!(op, 0xEC | 0xFA) { 2 } else { 1 }, &mut o)?;
                if op < 0xE0 { self.with_two(op & 0x1F, &o) } else { self.with_many(op & 0x1F, &o) }
            }
        }
    }

    fn operands(&mut self, bytes: usize, o: &mut Operands) -> Result<(), Fault> {
        let kinds = if bytes == 2 { self.next_word()? } else { (self.next()? as u16) << 8 | 0xFF };
        for i in 0..8 {
            let kind = (kinds >> (14 - i * 2) & 3) as u8;
            if kind == 3 {
                break;
            }
            o.all[i] = self.operand(kind)?;
            o.count = i + 1;
        }
        Ok(())
    }

    fn unknown(&self) -> Fault {
        Fault::Instruction(self.memory.byte(self.began).unwrap_or(0), self.began)
    }

    fn call_and_store(&mut self, o: &Operands) -> Result<(), Fault> {
        let to = self.next()?;
        self.call(o.all[0], o.rest(), Then::Store(to))
    }

    fn with_two(&mut self, op: u8, o: &Operands) -> Result<(), Fault> {
        let [a, b, ..] = o.all;
        let (x, y) = (a as i16, b as i16);
        if o.count < 2 && op != 1 {
            return Err(self.unknown());
        }
        match op {
            1 => self.branch(o.rest().contains(&a)),
            2 => self.branch(x < y),
            3 => self.branch(x > y),
            4 | 5 => {
                let value = self.look(a)?.wrapping_add(if op == 4 { u16::MAX } else { 1 });
                self.change(a, value)?;
                self.branch(if op == 4 { (value as i16) < y } else { value as i16 > y })
            }
            6 => {
                let is_in = self.memory.relative(a, PARENT)? == b;
                self.branch(is_in)
            }
            7 => self.branch(a & b == b),
            8 => self.store(a | b),
            9 => self.store(a & b),
            10 => {
                let has = self.memory.has(a, b)?;
                self.branch(has)
            }
            11 | 12 => self.memory.set_attribute(a, b, op == 11),
            13 => self.change(a, b),
            14 => self.memory.insert(a, b),
            15 => {
                let value = self.memory.word(address(a, b, 2))?;
                self.store(value)
            }
            16 => {
                let value = self.memory.byte(address(a, b, 1))?;
                self.store(value.into())
            }
            17 => {
                let value = self.memory.value(a, b)?;
                self.store(value)
            }
            18 => {
                let place = self.memory.property(a, b)?.map_or(0, |p| p.0 as u16);
                self.store(place)
            }
            19 => {
                let next = self.memory.next_property(a, b)?;
                self.store(next)
            }
            20 => self.store(a.wrapping_add(b)),
            21 => self.store(a.wrapping_sub(b)),
            22 => self.store(a.wrapping_mul(b)),
            23 | 24 if b == 0 => Err(Fault::Divided(self.began)),
            23 => self.store(x.wrapping_div(y) as u16),
            24 => self.store(x.wrapping_rem(y) as u16),
            25 if self.memory.version >= 4 => self.call_and_store(o),
            26 if self.memory.version >= 5 => self.call(a, o.rest(), Then::Nothing),
            27 if self.memory.version >= 5 => {
                self.screen.set_colours(a, b);
                Ok(())
            }
            28 if self.memory.version >= 5 => {
                // Out of all routines above that one.
                let depth = b as usize;
                if depth < 2 || depth > self.frames.len() || self.frames[depth..].iter().any(|f| f.then == Then::Interrupt) {
                    return Err(Fault::Stack(self.began));
                }
                self.frames.truncate(depth);
                self.give_back(a)
            }
            _ => Err(self.unknown()),
        }
    }

    fn with_one(&mut self, op: u8, a: u16) -> Result<(), Fault> {
        match op {
            0 => self.branch(a == 0),
            1 | 2 => {
                let other = self.memory.relative(a, if op == 1 { SIBLING } else { CHILD })?;
                self.store(other)?;
                self.branch(other != 0)
            }
            3 => {
                let parent = self.memory.relative(a, PARENT)?;
                self.store(parent)
            }
            4 => {
                let length = self.memory.length_of(a)?;
                self.store(length)
            }
            5 | 6 => {
                let value = self.look(a)?.wrapping_add(if op == 5 { 1 } else { u16::MAX });
                self.change(a, value)
            }
            7 => self.say_text(a.into()).map(|_| ()),
            8 if self.memory.version >= 4 => {
                let to = self.next()?;
                self.call(a, &[], Then::Store(to))
            }
            9 => self.memory.remove(a),
            10 => {
                let mut letters = Vec::new();
                self.memory.name(a, &mut letters)?;
                self.say_all(&letters)
            }
            11 => self.give_back(a),
            12 => {
                self.program = self.program.wrapping_add_signed(a as i16 as i32 - 2);
                Ok(())
            }
            13 => self.say_text(self.memory.string(a)).map(|_| ()),
            14 => {
                let value = self.look(a)?;
                self.store(value)
            }
            15 if self.memory.version <= 4 => self.store(!a),
            15 => self.call(a, &[], Then::Nothing),
            _ => Err(self.unknown()),
        }
    }

    fn alone(&mut self, op: u8) -> Result<(), Fault> {
        let version = self.memory.version;
        match op {
            0 | 1 => self.give_back((op == 0) as u16),
            2 | 3 => {
                self.program = self.say_text(self.program)?;
                if op == 3 {
                    self.say(13)?;
                    self.give_back(1)?;
                }
                Ok(())
            }
            4 => Ok(()),
            5 if version <= 4 => self.save(),
            6 if version <= 4 => self.restore(),
            7 => {
                self.fuel -= COPY;
                self.begin();
                Ok(())
            }
            8 => {
                let value = self.pop()?;
                self.give_back(value)
            }
            9 if version <= 4 => self.pop().map(|_| ()),
            9 => self.store(self.frames.len() as u16),
            10 => {
                self.stop = Some(Stop::Over);
                Ok(())
            }
            11 => self.say(13),
            // Some of version 4 and later have it, too, where it means nothing.
            12 => {
                self.show_status();
                Ok(())
            }
            13 if version >= 3 => {
                self.fuel = 0;
                let whole = self.memory.is_whole();
                self.branch(whole)
            }
            15 if version >= 5 => self.branch(true),
            _ => Err(self.unknown()),
        }
    }

    fn save(&mut self) -> Result<(), Fault> {
        if self.interrupted || !self.tables.is_empty() {
            self.answer(0);
        } else {
            self.waits = Some(Waits::Save);
        }
        Ok(())
    }

    fn restore(&mut self) -> Result<(), Fault> {
        if self.interrupted || !self.tables.is_empty() {
            self.answer(0);
        } else {
            self.waits = Some(Waits::Load);
        }
        Ok(())
    }

    fn with_many(&mut self, op: u8, o: &Operands) -> Result<(), Fault> {
        let [a, b, c, d, ..] = o.all;
        let version = self.memory.version;
        match op {
            0 => self.call_and_store(o),
            1 => self.memory.set_word(address(a, b, 2), c),
            2 => self.memory.set_byte(address(a, b, 1), c as u8),
            3 => self.memory.set_value(a, b, c),
            4 => {
                self.show_status();
                if self.interrupted {
                    return Err(self.unknown());
                }
                let store = if version >= 5 { Some(self.next()?) } else { None };
                let size = self.memory.byte(a.into())? as usize;
                let most = if version >= 5 { size } else { size.saturating_sub(1) };
                let (tenths, routine) = if version >= 4 && c != 0 && d != 0 { (c, d) } else { (0, 0) };
                self.asked = self.asked.wrapping_add(1);
                self.waits = Some(Waits::Line { text: a.into(), parsed: b.into(), most, tenths, routine, store });
                Ok(())
            }
            5 => self.say(a),
            6 => self.say_number(a),
            7 => {
                let value = self.chance(a as i16);
                self.store(value)
            }
            8 => self.push(a),
            9 => {
                let value = self.pop()?;
                self.change(a, value)
            }
            10 if version >= 3 => {
                self.fuel -= DRAW;
                self.screen.split(a.into());
                Ok(())
            }
            11 if version >= 3 => {
                self.screen.choose(a);
                Ok(())
            }
            12 if version >= 4 => self.call_and_store(o),
            13 if version >= 4 => {
                self.fuel -= DRAW;
                self.screen.erase(a as i16);
                Ok(())
            }
            14 if version >= 4 => {
                if a == 1 {
                    self.screen.erase_line();
                }
                Ok(())
            }
            15 if version >= 4 => {
                self.screen.go(a, b);
                Ok(())
            }
            16 if version >= 4 => {
                let (row, column) = self.screen.place();
                self.memory.set_word(a.into(), row)?;
                self.memory.set_word(a as u32 + 2, column)
            }
            17 if version >= 4 => {
                self.screen.set_style(a);
                Ok(())
            }
            18 if version >= 4 => {
                self.screen.wraps = a != 0;
                Ok(())
            }
            19 if version >= 3 => self.stream(a as i16, b),
            // Lines from a file: a person types them here.
            20 if version >= 3 => Ok(()),
            21 if version >= 3 => {
                // Nobody has the sounds of a story. One without a number is a bleep.
                if self.bleeps.len() < 4 && matches!((o.count, a), (0, _) | (_, 1 | 2)) {
                    self.bleeps.push(a != 2);
                }
                Ok(())
            }
            22 if version >= 4 => {
                if self.interrupted {
                    return Err(self.unknown());
                }
                let store = self.next()?;
                let (tenths, routine) = if b != 0 && c != 0 { (b, c) } else { (0, 0) };
                self.asked = self.asked.wrapping_add(1);
                self.waits = Some(Waits::Key { tenths, routine, store });
                Ok(())
            }
            23 if version >= 4 => {
                let form = if o.count > 3 { d } else { 0x82 };
                let (size, is_word) = ((form & 0x7F) as u32, form & 0x80 != 0);
                self.fuel -= c as i32 / 2;
                let mut found = 0;
                for i in 0..c as u32 {
                    let at = b as u32 + i * size;
                    let value = if is_word { self.memory.word(at)? } else { self.memory.byte(at)?.into() };
                    if value == a {
                        found = at as u16;
                        break;
                    }
                }
                self.store(found)?;
                self.branch(found != 0)
            }
            24 if version >= 5 => self.store(!a),
            25 | 26 if version >= 5 => self.call(a, o.rest(), Then::Nothing),
            27 if version >= 5 => {
                let count = self.memory.byte(a as u32 + 1)? as u32;
                let text = (0..count).map(|i| self.memory.byte(a as u32 + 2 + i)).collect::<Result<Vec<u8>, _>>()?;
                let dictionary = if c == 0 { self.memory.dictionary() } else { c.into() };
                self.memory.tokenise(&text, 2, b.into(), dictionary, d != 0)
            }
            28 if version >= 5 => {
                let word = (0..b.min(9)).map(|i| self.memory.byte(a as u32 + c as u32 + i as u32)).collect::<Result<Vec<u8>, _>>()?;
                let code = self.memory.encoded(&word)?;
                code.iter().enumerate().try_for_each(|(i, byte)| self.memory.set_byte(d as u32 + i as u32, *byte))
            }
            29 if version >= 5 => self.copy(a.into(), b.into(), c as i16),
            30 if version >= 5 => {
                let (width, height, skip) = (b as u32, if o.count > 2 { c as u32 } else { 1 }, if o.count > 3 { d as u32 } else { 0 });
                if width * height > MOST_MOVED {
                    return Err(Fault::Address(a.into()));
                }
                self.fuel -= (width * height) as i32;
                let (row, column) = self.screen.place();
                for line in 0..height {
                    if line > 0 {
                        // Below the one before, if there are places.
                        if self.screen.is_upper() && self.tables.is_empty() { self.screen.go(row.saturating_add(line as u16), column) } else { self.say(13)? }
                    }
                    for i in 0..width {
                        let code = self.memory.byte(a as u32 + line * (width + skip) + i)?;
                        self.say(code.into())?;
                    }
                }
                Ok(())
            }
            31 if version >= 5 => {
                let given = self.frame().given as u16;
                self.branch(a <= given)
            }
            _ => Err(self.unknown()),
        }
    }

    fn copy(&mut self, from: u32, to: u32, size: i16) -> Result<(), Fault> {
        let count = size.unsigned_abs() as u32;
        self.fuel -= count as i32 / 4;
        if to == 0 {
            return (0..count).try_for_each(|i| self.memory.set_byte(from + i, 0));
        }
        let mut one = |i: u32| {
            let byte = self.memory.byte(from + i)?;
            self.memory.set_byte(to + i, byte)
        };
        // With a sign it is copied forwards even if that spoils it.
        if size > 0 && to > from { (0..count).rev().try_for_each(&mut one) } else { (0..count).try_for_each(&mut one) }
    }

    fn stream(&mut self, which: i16, table: u16) -> Result<(), Fault> {
        match which {
            1 | -1 => self.says = which > 0,
            // A transcript isn't kept: a story that asks sees that it is off.
            2 => {
                let flags = self.memory.word(FLAGS2)?;
                self.memory.set_word(FLAGS2, flags & !1)?;
            }
            3 => {
                if self.tables.len() >= MOST_TABLES {
                    return Err(Fault::Stack(self.began));
                }
                self.tables.push((table.into(), 0));
            }
            -3 => {
                if let Some((table, count)) = self.tables.pop() {
                    self.memory.set_word(table, count)?;
                }
            }
            _ => (),
        }
        Ok(())
    }

    fn extended(&mut self, op: u8, o: &Operands) -> Result<(), Fault> {
        let [a, b, ..] = o.all;
        match op {
            // Only a part of the memory, into a file of its own: there is none.
            0 | 1 if o.count > 0 => self.store(0),
            0 => self.save(),
            1 => self.restore(),
            2 => self.store(match b as i16 {
                n @ 0..=15 => a << n,
                n @ -15..=-1 => a >> -n,
                _ => 0,
            }),
            3 => self.store(match b as i16 {
                n @ 0..=15 => a << n,
                n => ((a as i16) >> n.unsigned_abs().min(15)) as u16,
            }),
            4 => {
                let before = self.screen.set_font(a);
                self.store(before)
            }
            9 => {
                self.fuel -= COPY;
                if self.interrupted {
                    return self.store(0);
                }
                let state = self.snapshot(self.program);
                self.undo.push_back(state);
                while self.undo.len() > MOST_STATES || self.undo.len() > 1 && self.undo.iter().map(Snapshot::len).sum::<usize>() > MOST_UNDO {
                    self.undo.pop_front();
                }
                self.store(1)
            }
            10 => {
                self.fuel -= COPY;
                let state = if self.interrupted { None } else { self.undo.pop_back() };
                let done = state.is_some_and(|s| self.go_to(&s));
                self.store(if done { 2 } else { 0 })
            }
            11 => {
                // Into a table goes what the story can read there.
                let code = char::from_u32(a.into()).filter(|c| !c.is_control());
                match code {
                    Some(letter) if self.tables.is_empty() => {
                        if self.says {
                            self.screen.put(letter);
                        }
                        Ok(())
                    }
                    Some(letter) => self.say(self.memory.code(letter).unwrap_or(b'?'.into())),
                    None => Ok(()),
                }
            }
            12 => {
                let letter = char::from_u32(a.into()).filter(|c| !c.is_control());
                let can_type = letter.is_some_and(|c| self.memory.code(c).is_some());
                // Those of western Europe are there, and lines.
                let is_there = letter.is_some_and(|c| can_type || (c as u32) < 0x180 || matches!(c as u32, 0x2010..=0x2026 | 0x2500..=0x259F));
                self.store(is_there as u16 | (can_type as u16) << 1)
            }
            13 => {
                self.screen.set_true_colours(a, b);
                Ok(())
            }
            // Pictures, a mouse and windows of any size: version 6.
            5..=8 | 16..=28 => Err(self.unknown()),
            // Later standards may have more. What stores something can't be told from the others.
            _ => Ok(()),
        }
    }
}

struct Operands {
    all: [u16; 8],
    count: usize,
}

impl Operands {
    /// Those behind the first one.
    fn rest(&self) -> &[u16] {
        self.all.get(1..self.count).unwrap_or(&[])
    }
}

/// Of an entry of a table: it goes round at the end of the 64 KB.
fn address(table: u16, n: u16, size: u16) -> u32 {
    table.wrapping_add(n.wrapping_mul(size)).into()
}
