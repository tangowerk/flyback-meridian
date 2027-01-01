//! A made-up Greaseweazle with a made-up drive and a made-up disk. It answers the real protocol byte by byte, as the firmware does (read in its source, not
//! measured), has a clock of its own, and everything that can go wrong does so when it is told to.

use crate::drive::Kind;
use crate::flux::Turn;
use crate::gw::{self, Fault, Port, push_hole, push_time};
use alloc::{collections::{BTreeMap, VecDeque}, rc::Rc, vec, vec::Vec};
use core::cell::RefCell;

pub const HZ: u32 = 72_000_000;
/// Angles on the disk: parts of a turn.
const ROUND: u32 = 14_400_000;
/// A device holds so much of what nobody has taken yet.
const BUFFER: usize = 128 << 10;
/// Without a word for so long everything is switched off.
const WATCH_US: u64 = 10_000_000;

/// What goes wrong.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trouble {
    /// No disk, or one without an index hole.
    pub empty: bool,
    pub no_hole: bool,
    pub protected: bool,
    pub no_drive: bool,
    /// The next so many readings or writings don't get through.
    pub overflows: u8,
    pub underflows: u8,
    /// It is pulled out after so many bytes from it.
    pub gone_after: Option<usize>,
    /// It stops in the middle of an answer, after so many.
    pub silent_after: Option<usize>,
    /// The next so many steps are lost.
    pub lost_steps: u8,
    /// Every so many changes one is somewhere else, so that sectors are damaged.
    pub noise: u32,
    /// The same, but only the next so many times.
    pub noisy: u8,
    /// What is written comes to nothing: the head is dirty.
    pub deaf: bool,
    pub old_loader: bool,
}

/// A disk by places in 96 tracks in an inch, or whatever its drive has, and sides: where the field changes.
pub type Disk = BTreeMap<(u8, u8), Vec<u32>>;

pub struct Sim {
    pub kind: Kind,
    /// In hundredths of a turn in a minute.
    pub rpm100: u32,
    pub trouble: Trouble,
    pub disk: Disk,
    /// Microseconds since the beginning.
    pub now: u64,
    /// How often something was written or erased.
    pub writes: u32,
    /// All commands, for whoever wants to know what was done.
    pub log: Vec<u8>,
    spoke: u64,
    bus: u8,
    unit: Option<u8>,
    motor: bool,
    head: u8,
    /// Where it really is, and where the device thinks it is.
    cylinder: u8,
    thinks: Option<u8>,
    status: u8,
    came: Vec<u8>,
    /// A stream to be written is coming: whether it waits for the hole.
    writing: Option<bool>,
    out: VecDeque<u8>,
    /// Bytes from it until now.
    pub given: usize,
    seed: u32,
}

impl Sim {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind, rpm100: if kind == Kind::Fine { 36_000 } else { 30_000 }, trouble: Trouble::default(), disk: Disk::new(), now: 0, writes: 0, log: Vec::new(), spoke: 0, bus: 0, unit: None, motor: false, head: 0,
            cylinder: 7, thinks: None, status: 0, came: Vec::new(), writing: None, out: VecDeque::new(), given: 0, seed: 1,
        }
    }

    /// Where on the disk the head is. That of a drive for 48 tracks in an inch makes steps of two.
    fn place(&self) -> (u8, u8) {
        (if self.kind == Kind::Wide { self.cylinder * 2 } else { self.cylinder }, self.head)
    }

    /// Something laid there from outside, as another drive would have written it. `place`: as in `Disk`.
    pub fn put(&mut self, place: (u8, u8), turn: &Turn) {
        let mut at = 0u64;
        let all = turn.gaps.iter().map(|g| {
            at += u64::from(*g);
            (at * u64::from(ROUND) / u64::from(turn.ticks.max(1))).min(u64::from(ROUND) - 1) as u32
        });
        self.disk.insert(place, all.collect());
    }

    fn turn_ticks(&self) -> u64 {
        u64::from(HZ) * 6000 / u64::from(self.rpm100)
    }

    /// Where the disk stands.
    fn angle(&self) -> u64 {
        self.now * u64::from(HZ) / 1_000_000 % self.turn_ticks()
    }

    fn pass(&mut self, ticks: u64) {
        self.now += ticks * 1_000_000 / u64::from(HZ);
    }

    fn has_hole(&self) -> bool {
        self.motor && !self.trouble.empty && !self.trouble.no_hole
    }

    /// As after clearing the line: it listens, and nothing is written any more.
    pub fn clear(&mut self) {
        self.came.clear();
        self.writing = None;
        self.spoke = self.now;
        // What is on its way already still comes.
        self.out.truncate(64);
    }

    pub fn is_gone(&self) -> bool {
        self.trouble.gone_after.is_some_and(|n| self.given >= n)
    }

    /// Bytes for it.
    pub fn take(&mut self, data: &[u8]) {
        if self.now - self.spoke > WATCH_US {
            (self.unit, self.motor) = (None, false);
        }
        self.spoke = self.now;
        self.came.extend(data);
        loop {
            if let Some(hole) = self.writing {
                let Some(end) = self.came.iter().position(|b| *b == 0) else { return };
                let stream: Vec<u8> = self.came.drain(..=end).collect();
                self.writing = None;
                self.status = self.write(&stream, hole);
                self.out.push_back(self.status);
                continue;
            }
            let &[_, len, ..] = &self.came[..] else { return };
            let len = usize::from(len).max(2);
            if self.came.len() < len {
                return;
            }
            let command: Vec<u8> = self.came.drain(..len).collect();
            self.log.push(command[0]);
            self.command(&command);
        }
    }

    /// What it has for whoever asks, so many bytes at most.
    pub fn give(&mut self, most: usize) -> Vec<u8> {
        let mut n = most.min(self.out.len());
        for limit in [self.trouble.gone_after, self.trouble.silent_after].into_iter().flatten() {
            n = n.min(limit.saturating_sub(self.given));
        }
        self.given += n;
        self.out.drain(..n).collect()
    }

    fn command(&mut self, command: &[u8]) {
        let mut more = Vec::new();
        let code = match command {
            [gw::GET_INFO, 3, 0] => {
                more = vec![1, 6, u8::from(!self.trouble.old_loader), 22];
                more.extend(HZ.to_le_bytes());
                more.extend([4, 2, 0, 7, 144, 0, 64, 0, 32, 0]);
                more.resize(32, 0);
                0
            }
            [gw::RESET, 2] => {
                (self.bus, self.unit, self.motor, self.thinks) = (0, None, false, None);
                0
            }
            [gw::SET_BUS, 3, bus @ 1..=2] => {
                self.bus = *bus;
                0
            }
            [gw::SET_PARAMS, 13, 0, ..] => 0,
            [gw::SELECT, 3, unit] if self.bus == 0 || *unit > 2 => if self.bus == 0 { 8 } else { 9 },
            [gw::SELECT, 3, unit] => {
                self.unit = Some(*unit);
                0
            }
            [gw::DESELECT, 2] => {
                self.unit = None;
                0
            }
            [gw::MOTOR, 4, _, _] if self.bus == 0 => 8,
            [gw::MOTOR, 4, _, on] => {
                self.motor = *on == 1;
                self.now += 750_000;
                0
            }
            [gw::SET_PIN, 4, pin, _] => if *pin == gw::PIN_DENSITY { 0 } else { 10 },
            [gw::GET_PIN, 3, pin] => {
                let is_low = self.unit.is_some() && !self.trouble.no_drive && match *pin {
                    gw::PIN_TRACK_0 => self.cylinder == 0,
                    gw::PIN_PROTECT => self.trouble.protected,
                    _ => false,
                };
                more.push(u8::from(!is_low));
                0
            }
            [gw::HEAD, 3, head @ 0..=1] => {
                self.head = *head;
                0
            }
            [gw::SEEK, 3, _] if self.unit.is_none() => 7,
            [gw::SEEK, 3, cylinder] => self.seek(*cylinder),
            [gw::READ_FLUX, 8, a, b, c, d, e, f] => {
                let (ticks, holes) = (u32::from_le_bytes([*a, *b, *c, *d]), u16::from_le_bytes([*e, *f]));
                self.out.extend([gw::READ_FLUX, 0]);
                return self.read(ticks, holes);
            }
            [gw::WRITE_FLUX, 4, _, _] if self.unit.is_none() => 7,
            [gw::WRITE_FLUX, 4, hole, _] if !self.trouble.protected => {
                self.writing = Some(*hole == 1);
                0
            }
            [gw::WRITE_FLUX, 4, ..] | [gw::ERASE_FLUX, 6, ..] if self.trouble.protected => 6,
            [gw::ERASE_FLUX, 6, a, b, c, d] => {
                self.out.extend([gw::ERASE_FLUX, 0]);
                let (ticks, from) = (u64::from(u32::from_le_bytes([*a, *b, *c, *d])), self.angle());
                self.lay(from, ticks, &[]);
                self.out.push_back(0);
                return;
            }
            [gw::GET_FLUX_STATUS, 2] => self.status,
            _ => 1,
        };
        self.out.extend([command[0], code]);
        if code == 0 {
            self.out.extend(more);
        }
    }

    fn seek(&mut self, to: u8) -> u8 {
        if self.trouble.no_drive {
            self.now += 1_500_000;
            return 3;
        }
        let from = *self.thinks.get_or_insert_with(|| {
            self.cylinder = 0;
            0
        });
        let most = self.kind.cylinders().1 - 1;
        for _ in 0..from.abs_diff(to) {
            self.now += 6000;
            if self.trouble.lost_steps > 0 {
                self.trouble.lost_steps -= 1;
            } else if to > from {
                self.cylinder = (self.cylinder + 1).min(most);
            } else {
                self.cylinder = self.cylinder.saturating_sub(1);
            }
        }
        self.thinks = Some(to);
        0
    }

    fn rand(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.seed >> 8
    }

    fn read(&mut self, ticks: u32, holes: u16) {
        self.status = 0;
        let turn = self.turn_ticks();
        if holes > 0 && !self.has_hole() {
            self.now += 2_000_000;
            self.status = 2;
            return self.out.push_back(0);
        }
        let from = self.angle();
        // From here to the last hole, or so long.
        let whole = if holes > 0 { turn - from + turn * u64::from(holes - 1) + 36_000 } else { u64::from(ticks) };
        let all = if self.trouble.empty || !self.motor { None } else { self.disk.get(&self.place()).cloned() };
        let noise = if self.trouble.noise > 0 && (self.trouble.noisy > 0 || self.trouble.noisy == 0) { self.trouble.noise } else { 0 };
        if self.trouble.noisy > 0 {
            self.trouble.noisy -= 1;
            if self.trouble.noisy == 0 {
                self.trouble.noise = 0;
            }
        }
        let (mut out, mut before, mut hole) = (Vec::new(), from, turn);
        let mut until = |to: u64, out: &mut Vec<u8>, before: u64| {
            while hole <= to {
                if self.has_hole() {
                    push_hole(out, (hole - before) as u32);
                }
                hole += turn;
            }
        };
        let mut count = 0;
        'turns: for round in 0.. {
            for at in all.iter().flatten() {
                let mut at = round * turn + u64::from(*at) * turn / u64::from(ROUND);
                // Nothing turns evenly.
                count += 1;
                at += [0, 3, 1, 4, 2][count % 5];
                if noise > 0 && count as u32 % noise == noise - 1 {
                    at += 90;
                }
                if at <= before {
                    continue;
                }
                if at > from + whole {
                    break 'turns;
                }
                until(at, &mut out, before);
                push_time(&mut out, (at - before) as u32);
                before = at;
            }
            if (round + 1) * turn > from + whole {
                break;
            }
        }
        until(from + whole, &mut out, before);
        self.pass(whole);
        if self.trouble.overflows > 0 {
            self.trouble.overflows -= 1;
            self.status = 4;
            out.truncate(1000);
        }
        self.out.extend(out);
        self.out.push_back(0);
    }

    fn write(&mut self, stream: &[u8], hole: bool) -> u8 {
        if hole && !self.has_hole() {
            self.now += 2_000_000;
            return 2;
        }
        if self.trouble.underflows > 0 {
            self.trouble.underflows -= 1;
            return 5;
        }
        let Some(gaps) = gw::written(stream, HZ) else { return 1 };
        let turn = self.turn_ticks();
        let from = if hole { 0 } else { self.angle() };
        let (mut at, mut all) = (0, Vec::new());
        for gap in gaps {
            at += u64::from(gap);
            if hole && at >= turn {
                break;
            }
            all.push(at);
        }
        let wait = (turn - self.angle()) * u64::from(hole);
        self.pass(wait);
        // The hole ends it if there is enough; else it ends here.
        let len = if hole { at.min(turn) } else { at };
        self.lay(from, len, &all);
        0
    }

    /// Changes at these times after `from`, and no others for so long.
    fn lay(&mut self, from: u64, ticks: u64, changes: &[u64]) {
        self.pass(ticks);
        self.writes += 1;
        if self.trouble.empty || self.trouble.deaf || !self.motor || self.unit.is_none() {
            return;
        }
        let turn = self.turn_ticks();
        let place = self.place();
        let jitter = self.rand() % 3;
        let angle = |at: u64| (((from + at) % turn) * u64::from(ROUND) / turn) as u32;
        let track = self.disk.entry(place).or_default();
        if ticks >= turn {
            track.clear();
        } else {
            let (a, b) = (angle(0), angle(ticks));
            track.retain(|t| if a <= b { *t < a || *t > b } else { *t < a && *t > b });
        }
        track.extend(changes.iter().map(|at| angle(at + u64::from(jitter))));
        track.sort_unstable();
        track.dedup();
    }
}

/// A line to it, as the system makes one from the real device. It can be held more than once, to see what became of the disk.
#[derive(Clone)]
pub struct Cable {
    pub sim: Rc<RefCell<Sim>>,
    /// Bytes at a time.
    pub piece: usize,
}

impl Cable {
    pub fn new(sim: Sim) -> Self {
        Self { sim: Rc::new(RefCell::new(sim)), piece: 4096 }
    }
}

impl Port for Cable {
    async fn send(&mut self, data: Vec<u8>) -> Result<(), Fault> {
        let sim = &mut *self.sim.borrow_mut();
        if sim.is_gone() {
            return Err(Fault::Gone);
        }
        data.chunks(self.piece).for_each(|piece| sim.take(piece));
        Ok(())
    }

    async fn some(&mut self, ms: u32) -> Result<Vec<u8>, Fault> {
        let sim = &mut *self.sim.borrow_mut();
        if sim.is_gone() {
            return Err(Fault::Gone);
        }
        // Whoever is too slow finds that the device had no room.
        if self.piece < 16 && sim.out.len() > BUFFER {
            sim.out.truncate(BUFFER);
            sim.out.push_back(0);
            sim.status = 4;
        }
        let some = sim.give(self.piece);
        if some.is_empty() {
            if sim.is_gone() {
                return Err(Fault::Gone);
            }
            sim.now += u64::from(ms) * 1000;
            return Err(Fault::Silent);
        }
        Ok(some)
    }

    async fn clear(&mut self) -> Result<(), Fault> {
        let sim = &mut *self.sim.borrow_mut();
        if sim.is_gone() {
            return Err(Fault::Gone);
        }
        sim.clear();
        Ok(())
    }
}
