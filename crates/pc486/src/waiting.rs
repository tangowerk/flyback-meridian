//! Programs wait a lot: for the clock, for a key, for the picture. If after some instructions everything is as it was, registers and memory, and
//! nothing outside was asked, then the same happens again and again until something comes from outside: so these rounds needn't be run, only
//! counted. It is exactly what would have happened, whenever somebody looks for it.
//!
//! Some go a long way round, through DOS and in and out of protected mode, longer than one [`Cpu::run`]. They are watched over several of them,
//! and then the processor sleeps: only its count goes on, until an interrupt comes or somebody writes into its memory. Then it does the part
//! of the round that is due.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use crate::blocks::Step;
use crate::flags::Flags;
use crate::fpu::Fpu;
use crate::segments::Segment;
use crate::{Bus, Cpu};

/// Instructions that a nap takes at most: about a millisecond at full speed. Longer would take time from others who share the processor.
const NAP: u64 = 1 << 16;
/// So many blocks are looked at, and where a round may begin.
const MOST: u32 = 256;
const BEGINS: [u32; 3] = [12, 48, 112];
/// Places in memory that a round writes to.
const NOTES: usize = 2048;
/// They are found again by their address in a table this large, of which half stays free.
const FOUND: usize = 2 * NOTES;
/// After that many failures in a row it is tried only at every so many calls.
const SELDOM: u32 = 16;
/// Whoever asks something outside so often isn't waiting, or at least not in a way that is seen here.
const TOUCHES: u32 = 6;
/// A long round: blocks that are looked at before the first try begins, of that try (each one after it has twice as many), and in all.
const SOON: u32 = 32;
const FIRST: u32 = 512;
const LONGEST: u32 = 6000;
/// So often something may come between.
const BREAKS: u32 = 24;
/// After a failure so many calls pass, each time twice as many, up to the second number.
const REST: (u32, u32) = (64, 4096);
/// The same while it waited a moment ago, for the first few failures.
const DOZE: u32 = 8;
const TRUST: u32 = 4;

/// All that decides what a program does next, but for the memory.
#[derive(Clone, PartialEq)]
struct Moment {
    eip: u32,
    r: [u32; 16],
    flags: Flags,
    seg: [Segment; 8],
    stack: u32,
    user: usize,
    cpl: u8,
    lines: [bool; 6],
    control: [u32; 4],
    dr: [u32; 8],
    tr: [u32; 8],
    tables: [(u32, u32); 2],
    system: [Segment; 2],
    fpu: Fpu,
}

/// When to look again.
#[derive(Clone, Default)]
pub(crate) struct Patience {
    left: u32,
    failures: u32,
    /// Places in `mem`, 4 bytes each, what was there, and where `noted` has them.
    notes: Vec<(u32, u32, u16)>,
    /// Their addresses, each at the first free place from its own on.
    noted: Noted,
    /// Blocks of a round when it waited the last time, else 0. Then it still does so most of the time.
    round: u32,
    long: Option<Box<Long>>,
    /// Calls before the next long one, and failures in a row.
    rest: (u32, u32),
    /// As `round`.
    long_round: u32,
    asleep: Option<Asleep>,
    strings: Strings,
    /// Never watch long rounds.
    short: bool,
    /// The program has said that it has nothing to do: nothing runs before this count, or until somebody wants to interrupt.
    nap: Option<u64>,
}

/// The processor really is where a round began.
#[derive(Clone)]
struct Asleep {
    from: u64,
    /// The last one is the end of the round.
    ends: Vec<End>,
    /// It has stopped within a string at the end of the call with this `until`. That takes one more, which the rest of the round comes later.
    within: Option<u64>,
}

/// Where a block ends, counted from the beginning of the round. The processor can only stop there, or from `string` on if the last instruction
/// is a string of several steps: otherwise that is the same number.
#[derive(Clone, Copy)]
struct End {
    at: u32,
    string: u32,
}

/// What the block that runs says about its string, for a long watch.
#[derive(Clone, Copy, Default)]
struct Strings {
    /// The count at its first step.
    from: Option<u64>,
    /// It had to stop because the time was over.
    cut: bool,
}

/// So many rounds have to be slept through, or the watch wasn't worth it.
const WORTH: u64 = 8;

/// A long round that is watched.
#[derive(Clone)]
struct Long {
    begin: Moment,
    from: u64,
    /// Blocks since then, how many there may be, and all of them.
    blocks: u32,
    most: u32,
    all: u32,
    breaks: u32,
    ends: Vec<End>,
}

#[derive(Clone)]
struct Noted(Vec<u32>);

impl Default for Noted {
    fn default() -> Self {
        // No address of 4 bytes.
        Self(vec![!0; FOUND])
    }
}

impl Asleep {
    fn round(&self) -> u64 {
        self.ends.last().map_or(1, |e| e.at as u64)
    }
}

impl Patience {
    fn rest_longer(&mut self) {
        let failures = self.rest.1;
        // Once is nothing: an interrupt may have come at a bad moment.
        let pause = match failures {
            0 if self.long_round > 0 => 0,
            _ if self.long_round > 0 => DOZE,
            _ => (REST.0 << failures).min(REST.1),
        };
        self.rest = (pause, (failures + 1).min(6));
    }
}

impl<B: Bus> Cpu<B> {
    fn moment(&self) -> Moment {
        Moment {
            eip: self.eip,
            r: self.r,
            flags: self.flags.clone(),
            seg: self.seg,
            stack: self.stack,
            user: self.user,
            cpl: self.cpl,
            lines: [self.intr, self.shadow, self.halted, self.task_is_wide, self.fpu_error, self.quiet],
            control: [self.cr0, self.cr2, self.cr3, self.a20],
            dr: self.dr,
            tr: self.tr,
            tables: [self.gdt, self.idt],
            system: [self.ldt, self.task],
            fpu: self.fpu.clone(),
        }
    }

    /// Behind an IN AL,DX: if the program asks this port again and again until a bit is another one, and it will stay as it is for a while,
    /// these rounds are only counted. `took`: what the port has cost.
    #[inline]
    pub(crate) fn ask_again(&mut self, o: Step<B>, port: u16, v: u32, took: u64) {
        // Nobody may want to look around before the next block.
        if self.count >= self.chain {
            return;
        }
        let steady = self.bus.steady_for(port, self.count);
        if steady > 0
            && let Some(instructions) = self.asks_until(o, v)
        {
            let round = instructions + took;
            self.count += (steady.min(self.chain - self.count) - 1) / round * round;
        }
    }

    /// Whether the block that runs is nothing but [MOV DX,n;] IN AL,DX; TEST AL,n; JZ or JNZ to its beginning, and goes on with this value:
    /// how many instructions that are.
    fn asks_until(&self, o: Step<B>, v: u32) -> Option<u64> {
        let (begin, count) = self.blocks.now()?;
        let next = o.next as usize;
        let block = self.mem.get(begin..begin + next + 4)?;
        let before = match (o.len, next) {
            (1, 1) => 0,
            // The number has 2 or 4 bytes: either way there is nothing else.
            (1, 4 | 6) if block[0] == 0xBA && count == 4 => 1,
            _ => return None,
        };
        let [test, bits, jump, by] = block[next..] else { return None };
        let goes_on = match jump {
            0x74 => v as u8 & bits == 0,
            0x75 => v as u8 & bits != 0,
            _ => false,
        };
        (test == 0xA8 && goes_on && by as i8 as isize == -(next as isize + 4) && count == before + 3).then_some(count)
    }

    fn word(&self, at: u32) -> u32 {
        self.mem.get(at as usize..at as usize + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Before something is written there.
    pub(crate) fn note(&mut self, at: u32, bytes: u32) {
        for at in [at & !3, (at + bytes - 1) & !3] {
            let mut place = at as usize / 4 % FOUND;
            while ![at, !0].contains(&self.patience.noted.0[place]) {
                place = (place + 1) % FOUND;
            }
            if self.patience.noted.0[place] == at {
                continue;
            }
            if self.patience.notes.len() == NOTES {
                self.touched = true;
                return;
            }
            self.patience.noted.0[place] = at;
            let was = self.word(at);
            self.patience.notes.push((at, was, place as u16));
        }
    }

    /// Runs a little, and if the program only waits, `count` is close to `until` afterwards.
    pub(crate) fn wait(&mut self) {
        if self.patience.long.is_some() {
            return self.watch();
        }
        self.patience.rest.0 = self.patience.rest.0.saturating_sub(1);
        if self.patience.left > 0 {
            self.patience.left -= 1;
            return;
        }
        self.see_writes();
        self.watching = true;
        let found = self.is_waiting();
        self.watching = false;
        let p = &mut self.patience;
        if found == Some(false) && p.rest.0 == 0 && !p.short {
            self.watching = true;
            self.begin_long();
            return self.watch();
        }
        let found = found == Some(true);
        p.failures = if found { 0 } else { (2 * p.failures + 1).min(SELDOM) };
        p.left = p.failures;
    }

    /// `None`: it does something. False: that can't be seen in such a short time.
    fn is_waiting(&mut self) -> Option<bool> {
        let (mut begin, mut from) = (self.moment(), self.count);
        self.forget_notes();
        let round = core::mem::take(&mut self.patience.round);
        // Right from the beginning if it is known what to look for, and again if there was something else before.
        let begins = if round > 0 { [round, 2 * round + 12, MOST] } else { BEGINS };
        let (mut touches, mut began) = (0, 0);
        for n in 0..MOST {
            if !self.turn::<true>() {
                // The end of a call is none of the program's doing.
                return (touches == 0 && !self.halted).then_some(false);
            }
            touches += self.touched as u32;
            if touches == TOUCHES {
                return None;
            }
            if self.touched || begins.contains(&n) {
                (begin, from) = (self.moment(), self.count);
                self.forget_notes();
                began = n + 1;
            } else if self.eip == begin.eip && self.r == begin.r && self.count < self.until && self.moment() == begin && self.patience.notes.iter().all(|n| self.word(n.0) == n.1) {
                let round = self.count - from;
                self.count += (self.until - 1 - self.count) / round.max(1) * round;
                self.patience.round = n + 1 - began;
                return Some(true);
            }
        }
        Some(false)
    }

    fn forget_notes(&mut self) {
        let p = &mut self.patience;
        p.notes.drain(..).for_each(|n| p.noted.0[n.2 as usize] = !0);
        self.touched = false;
    }

    fn begin_long(&mut self) {
        self.forget_notes();
        self.patience.strings = Strings::default();
        self.patience.long = Some(Box::new(Long { begin: self.moment(), from: self.count, blocks: 0, most: SOON, all: 0, breaks: 0, ends: Vec::new() }));
    }

    /// Goes on with a long round, to the end of this call or of the watch.
    fn watch(&mut self) {
        let Some(mut l) = self.patience.long.take() else { return };
        while self.turn::<true>() {
            (l.blocks, l.all) = (l.blocks + 1, l.all + 1);
            l.breaks += self.touched as u32;
            let string = core::mem::take(&mut self.patience.strings);
            let at = (self.count - l.from) as u32;
            l.ends.push(End { at, string: string.from.map_or(at, |from| (from - l.from) as u32) });
            let known = self.patience.long_round;
            if l.all > if known > 0 { (8 * known).min(LONGEST) } else { LONGEST } || l.breaks > BREAKS {
                if known > 0 && self.patience.rest.1 >= TRUST {
                    // Not even after some pauses: it does something else now, for which the failures don't count.
                    (self.patience.long_round, self.patience.rest.1) = (0, 0);
                }
                self.patience.rest_longer();
                self.stop_watching();
                return;
            }
            // A round with a stop in a string is one longer than the others, and while an interrupt has to wait, blocks may be shorter.
            let anew = if self.touched || string.cut || self.intr {
                Some(SOON)
            } else if l.blocks >= l.most {
                Some(if l.most == SOON { if known > 0 { known + known / 4 } else { FIRST } } else { 2 * l.most })
            } else {
                None
            };
            if let Some(most) = anew {
                (l.begin, l.from, l.blocks, l.most) = (self.moment(), self.count, 0, most);
                l.ends.clear();
                self.forget_notes();
            } else if self.eip == l.begin.eip && self.r == l.begin.r && self.moment() == l.begin && self.patience.notes.iter().all(|n| self.word(n.0) == n.1) {
                (self.patience.long_round, self.patience.asleep) = (l.blocks, Some(Asleep { from: l.from, ends: l.ends, within: None }));
                self.stop_watching();
                self.sleep();
                return;
            }
        }
        self.patience.long = Some(l);
    }

    fn stop_watching(&mut self) {
        self.patience.long = None;
        self.watching = false;
        self.forget_notes();
    }

    /// Whether the processor still sleeps in a call of `run`.
    pub(crate) fn sleeps(&mut self) -> bool {
        if self.patience.asleep.is_some() && self.intr {
            self.wake();
        }
        self.sleep();
        self.patience.asleep.is_some()
    }

    /// Counts up to where the processor would stop at the end of this call.
    fn sleep(&mut self) {
        let Some(a) = &mut self.patience.asleep else { return };
        if self.count >= self.until {
            return;
        }
        a.from += a.within.take().is_some() as u64;
        let part = (self.until - a.from) % a.round();
        self.count = self.until - part;
        if part > 0 {
            let end = a.ends[a.ends.partition_point(|e| (e.at as u64) < part)];
            if end.string < end.at && part < end.at as u64 {
                a.within = Some(self.until);
                self.count += part.max(end.string as u64) + 1;
            } else {
                self.count += end.at as u64;
            }
        }
    }

    /// A string is about to take its first step.
    #[inline(always)]
    pub(crate) fn string_begins(&mut self, several: bool) {
        if self.watching && several {
            self.patience.strings.from = Some(self.count);
        }
    }

    /// It stops before its end: `by_itself`, or because the time is over.
    #[inline(always)]
    pub(crate) fn string_stops(&mut self, by_itself: bool) {
        self.patience.strings.cut |= !by_itself;
    }

    /// The program that runs has nothing to do for now.
    pub(crate) fn nap(&mut self) {
        self.patience.nap = Some(self.count + NAP);
        // Not a part of a round, and the devices have to go on in the meantime.
        (self.touched, self.away) = (true, true);
    }

    /// True: it naps for all of this call. A request ends it even while interrupts are off: the program is already on its way to switch them on.
    pub(crate) fn naps(&mut self) -> bool {
        let Some(end) = self.patience.nap else { return false };
        if !self.intr {
            self.count = self.count.max(end.min(self.until));
            if self.count < end {
                return true;
            }
        }
        self.patience.nap = None;
        self.count >= self.until
    }

    /// To be called before somebody looks at the processor or changes its memory, between two calls of [`Cpu::run`]: if it sleeps through a round
    /// in which the program only waits, what is due of that is done now. Nothing outside is asked in it.
    pub fn wake(&mut self) {
        let Some(a) = self.patience.asleep.take() else { return };
        let (now, until, intr) = (self.count, self.until, self.intr);
        let to = a.within.unwrap_or(now);
        (self.count, self.until, self.intr) = (to - (to - a.from) % a.round(), to, false);
        while self.turn::<false>() {}
        debug_assert_eq!(self.count, now);
        (self.until, self.intr) = (until, intr);
        if now - a.from >= WORTH * a.round() {
            // Most of the time it sleeps again soon.
            (self.patience.left, self.patience.rest) = (0, (0, 0));
        } else {
            self.patience.rest_longer();
        }
    }

    /// The same for a state: whoever goes on from it knows nothing of all this.
    pub(crate) fn wake_for_good(&mut self) {
        self.wake();
        self.stop_watching();
        self.patience = Patience { short: self.patience.short, ..Default::default() };
    }

    /// Never sleeps through long rounds, so that everybody may look at it at any time. For tests.
    pub fn stay_awake(&mut self) {
        self.wake();
        self.patience.short = true;
    }
}
