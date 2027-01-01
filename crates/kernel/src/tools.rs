//! The shell's tools: programs from files (crates/process), which run in slices on core 3 whenever nobody else wants it (cores.rs).
//!
//! Whose turn it is core 0 says, in each turn of the main loop, and it gives core 3 to one tool for some milliseconds. On core 3 the tool runs at EL0 and with
//! a map of its own, in which there is nothing but its own memory; whenever it asks something or touches memory that isn't there yet, `Process` is asked what to
//! do, at EL1 but still on core 3. What only the rest of the system can answer waits there until core 0 looks at it, and so does what the tool says.
//! While core 3 is with a tool core 0 doesn't touch that one, and afterwards core 3 doesn't.
//!
//! There is no time limit: a tool that computes for hours takes nothing from anybody, and one that hangs is ended with Ctrl+C.
//!
//! Memory is given in units of 64 KB, and a byte for each says who has it. So whatever happens to a tool, all of it comes back.

use crate::{cores, heap::{self, TOOLS}, gic::Masked, mmu, post, println, record, rng, time};
use alloc::{boxed::Box, format, string::{String, ToString}, sync::Arc, vec::Vec};
use core::cell::UnsafeCell;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering::{Acquire, Relaxed, Release}};
use core::task::Poll;
use luneo_beam_home::{Answer, Fault, Look, Task};
use luneo_beam_process::{BASE, Begin, End, Error, Host, Next, PLACES, Process, Reply, Rights, Trap, UNIT};

/// So many at once, for a long pipe.
const MOST: usize = 8;
const UNITS: usize = (TOOLS.end - TOOLS.start) / UNIT;
/// A slice of time, if somebody waits, or may want to know what it has said.
const SLICE_US: u64 = 8_000;
/// After this long without core 3 a picture is made without that core.
const WAITS_US: u64 = 100_000;
/// Of the kernel's memory: what is never kept for them. A large game with all that is read for it needs less.
const LEFT: usize = 32 << 20;
/// Their numbers begin here, so that nobody takes them for games.
const FIRST: u32 = 1000;

/// Whose each unit is: 0 nobody's, else the slot from 1.
struct Pool(UnsafeCell<[u8; UNITS]>);
// SAFETY: core 3 has it while it is with a tool, else core 0.
unsafe impl Sync for Pool {}
static POOL: Pool = Pool(UnsafeCell::new([0; UNITS]));
static USED: AtomicUsize = AtomicUsize::new(0);
/// There was a tool since the start: the memory isn't tested any more.
static BEGUN: AtomicBool = AtomicBool::new(false);
/// The one that core 3 is with.
static NOW: AtomicPtr<Run> = AtomicPtr::new(null_mut());

pub fn is_begun() -> bool {
    BEGUN.load(Relaxed)
}

/// Whether one has memory.
pub fn are_there() -> bool {
    USED.load(Relaxed) > 0
}

/// Bytes that they have, and could have.
pub fn memory() -> (usize, usize) {
    (USED.load(Relaxed) * UNIT, UNITS * UNIT)
}

/// Its memory and its map: what `Process` works with, on core 3.
struct Room {
    slot: usize,
    /// The next unit to look at.
    next: usize,
    /// Where its tables are, and how many of the last unit for them are in use. 0: none yet.
    level1: usize,
    tables: usize,
    in_use: usize,
}
const TABLE: usize = 4096;

impl Room {
    fn unit(&mut self) -> Option<usize> {
        // SAFETY: see Pool; core 3 is with the tool, and that is us.
        let pool = unsafe { &mut *POOL.0.get() };
        let unit = (self.next..UNITS).chain(0..self.next).find(|i| pool[*i] == 0)?;
        pool[unit] = self.slot as u8 + 1;
        USED.fetch_add(1, Relaxed);
        self.next = (unit + 1) % UNITS;
        // SAFETY: RAM for this, and it is nobody's until now.
        unsafe { core::ptr::write_bytes(at(unit) as *mut u8, 0, UNIT) };
        Some(unit)
    }

    /// A page of zeros.
    fn table(&mut self) -> Option<usize> {
        if self.tables == 0 || self.in_use == UNIT / TABLE {
            self.tables = at(self.unit()?);
            self.in_use = 0;
        }
        self.in_use += 1;
        Some(self.tables + (self.in_use - 1) * TABLE)
    }

    fn begin(&mut self) -> bool {
        let (Some(level1), Some(level2)) = (self.table(), self.table()) else { return false };
        // SAFETY: new pages, and `release` has made the cores forget the map that was there before.
        unsafe { mmu::begin_tool(level1 as *mut u64, level2) };
        self.level1 = level1;
        true
    }

    /// Where the 16 entries for this place are. `make`: also if there is no table for it yet.
    fn entries(&mut self, place: usize, make: bool) -> Option<*mut u64> {
        assert!(place < PLACES);
        let level2 = (self.level1 + TABLE + place / 32 * 8) as *mut u64;
        // SAFETY: one of our own tables: `begin` has made these two in a row.
        let table = unsafe { level2.read_volatile() };
        let table = match table {
            0 if !make => return None,
            0 => {
                let new = self.table()?;
                // SAFETY: as above.
                unsafe { level2.write_volatile(mmu::table_at(new)) };
                new
            }
            table => table as usize & !0xFFF,
        };
        Some((table + place % 32 * 16 * 8) as *mut u64)
    }
}

fn at(unit: usize) -> usize {
    assert!(unit < UNITS);
    TOOLS.start + unit * UNIT
}

impl Host for Room {
    fn take(&mut self) -> Option<u16> {
        self.unit().map(|unit| unit as u16)
    }

    fn give(&mut self, unit: u16) {
        // SAFETY: as in `unit`.
        let pool = unsafe { &mut *POOL.0.get() };
        assert!(pool[unit as usize] == self.slot as u8 + 1, "a tool gives back what it doesn't have");
        pool[unit as usize] = 0;
        USED.fetch_sub(1, Relaxed);
    }

    fn room(&self) -> usize {
        UNITS - USED.load(Relaxed)
    }

    fn all(&self) -> usize {
        UNITS
    }

    fn bytes(&mut self, unit: u16) -> &mut [u8] {
        // SAFETY: RAM that is only this tool's, which stands still.
        unsafe { core::slice::from_raw_parts_mut(at(unit as usize) as *mut u8, UNIT) }
    }

    fn map(&mut self, place: usize, unit: u16, rights: Rights) -> bool {
        let Some(entries) = self.entries(place, true) else { return false };
        // SAFETY: 16 entries of one of our own tables.
        let had = unsafe { entries.read_volatile() } != 0;
        if had {
            self.unmap(place);
        }
        if !(rights.read || rights.write || rights.run) {
            return true;
        }
        if rights.run {
            mmu::make_code(at(unit as usize), UNIT);
        }
        // SAFETY: as above.
        (0..16).for_each(|i| unsafe { entries.add(i).write_volatile(mmu::tool_page(at(unit as usize) + i * TABLE, rights.write, rights.run)) });
        mmu::tables_written();
        true
    }

    fn unmap(&mut self, place: usize) {
        if let Some(entries) = self.entries(place, false) {
            // SAFETY: as in `map`.
            (0..16).for_each(|i| unsafe { entries.add(i).write_volatile(0) });
            mmu::forget_tool(self.slot);
        }
    }

    fn micros(&self) -> u64 {
        time::micros()
    }

    fn spare(&self) -> usize {
        heap::kernel_free().saturating_sub(LEFT)
    }
}

/// What core 3 needs of a tool.
struct Run {
    room: Room,
    /// Its program, until it is in its memory.
    file: Option<(Arc<Vec<u8>>, Begin)>,
    process: Option<Process>,
    failed: Option<Error>,
    spent: u64,
}

/// On core 3: goes on with the tool until it has to wait, or somebody wants the core.
pub fn slice() {
    // The kernel's part of it isn't interrupted: `gic::pause` waits until the tool goes on, and stops it there at once.
    let _masked = Masked::new();
    // SAFETY: `Tools::give` has put it there, and doesn't touch it until this is over.
    let run = unsafe { &mut *NOW.load(Acquire) };
    let begun = time::micros();
    if let Some((file, begin)) = run.file.take() {
        let process = if run.room.begin() { Process::start(&mut run.room, &file, begin) } else { Err(Error::Full) };
        match process {
            Ok(process) => run.process = Some(process),
            Err(why) => run.failed = Some(why),
        }
    }
    if let Some(process) = run.process.as_mut().filter(|p| p.is_ready())
        && process.resume(&mut run.room) == Next::Go
    {
        mmu::enter_tool(run.room.slot, run.room.level1);
        loop {
            let stopped = cores::run_tool(&mut process.registers);
            if stopped.why == cores::PAUSED || process.trap(&mut run.room, trap(stopped)) == Next::Stop {
                break;
            }
        }
        mmu::enter(None);
    }
    run.spent += time::micros() - begun;
}

fn trap(cores::Stopped { why, at }: cores::Stopped) -> Trap {
    const WRITES: u64 = 1 << 6;
    /// The address isn't in FAR_EL1.
    const NOWHERE: u64 = 1 << 10;
    const ODD: u64 = 0x21;
    let at = if why & NOWHERE == 0 { at } else { 0 };
    match why >> 26 & 0x3F {
        0x15 => Trap::Call,
        0x20 => Trap::Memory { at, write: false, run: true },
        0x24 if why & 0x3F == ODD => Trap::Odd { at },
        // `dc` and the like say that they write.
        0x24 => Trap::Memory { at, write: why & WRITES != 0, run: false },
        0x22 => Trap::Odd { at },
        0x26 => Trap::Odd { at: 0 },
        0x3C => Trap::Gives,
        _ => Trap::Code,
    }
}

struct Tool {
    id: u32,
    slot: usize,
    name: String,
    /// `Box::into_raw`: core 3 may have it.
    run: *mut Run,
    /// Core 3 was with it, and nobody has looked at it since.
    fresh: bool,
    /// Why it is over, if that doesn't come from itself.
    end: Option<End>,
    /// Nobody will ask for it any more.
    leaves: bool,
    /// Since when it could go on.
    waits: Option<u64>,
    share: Share,
}

#[derive(Default)]
struct Share {
    since: u64,
    spent: u64,
    share: u32,
}

/// Core 0's side.
#[derive(Default)]
pub struct Tools {
    all: Vec<Tool>,
    /// Core 3 is with this one, since then.
    on: Option<(u32, u64)>,
    last: u32,
}

impl Tools {
    pub fn start(&mut self, file: &Arc<Vec<u8>>, begin: &Begin) -> Answer<u32> {
        let no = |why: &str| Poll::Ready(Err(Fault::Other(why.to_string())));
        if !cores::has_tools() {
            return no("programs need all processors, and one doesn't work");
        }
        if record::shares_with_tools() && record::taken().is_some() {
            return no("a recording has the memory for programs");
        }
        let Some(slot) = (0..MOST).find(|slot| self.all.iter().all(|t| t.slot != *slot)) else {
            return if self.all.iter().any(|t| t.leaves) { Poll::Pending } else { no("too many programs run already") };
        };
        BEGUN.store(true, Relaxed);
        if post::is_at_tools() {
            return Poll::Pending;
        }
        let mut begin = begin.clone();
        rng::fill(&mut begin.seed);
        self.last += 1;
        let id = FIRST + self.last;
        let name = begin.words.first().map_or("", |w| w.rsplit('/').next().unwrap_or(w)).to_string();
        let run = Run { room: Room { slot, next: 0, level1: 0, tables: 0, in_use: 0 }, file: Some((file.clone(), begin)), process: None, failed: None, spent: 0 };
        self.all.push(Tool { id, slot, name, run: Box::into_raw(Box::new(run)), fresh: false, end: None, leaves: false, waits: None, share: Share::default() });
        Poll::Ready(Ok(id))
    }

    /// Whether core 3 is done with whoever it had.
    fn collect(&mut self) -> bool {
        let Some((id, _)) = self.on else { return true };
        if cores::is_tool_on() {
            return false;
        }
        self.on = None;
        if let Some(tool) = self.all.iter_mut().find(|t| t.id == id) {
            tool.fresh = true;
        }
        true
    }

    fn is_on(&self, id: u32) -> bool {
        self.on.is_some_and(|(on, _)| on == id)
    }

    /// The tool and what core 3 has of it, unless it is there now.
    fn tool(&mut self, id: u32) -> Option<(&mut Tool, &mut Run)> {
        self.collect();
        if self.is_on(id) {
            return None;
        }
        let tool = self.all.iter_mut().find(|t| t.id == id && !t.leaves)?;
        // SAFETY: made by `start`, only `free` takes it away, and core 3 isn't there.
        let run = unsafe { &mut *tool.run };
        Some((tool, run))
    }

    pub fn look(&mut self, id: u32) -> Option<Look> {
        if self.all.iter().all(|t| t.id != id || t.leaves) {
            return Some(Look { end: Some(End { code: 137, why: Some("isn't there any more".to_string()) }), ..Look::default() });
        }
        let (tool, run) = self.tool(id)?;
        tool.fresh = false;
        let mut look = Look { end: tool.end.clone(), ..Look::default() };
        if let Some(why) = run.failed {
            look.end = Some(End { code: 126, why: Some(why.to_string()) });
        }
        if let Some(process) = &mut run.process {
            look.news = core::iter::from_fn(|| process.news()).collect();
            look.want = process.want();
            look.end = look.end.or(process.end().cloned());
        }
        Some(look)
    }

    pub fn reply(&mut self, id: u32, reply: Reply) {
        if let Some(process) = self.tool(id).and_then(|(_, run)| run.process.as_mut()) {
            process.reply(reply);
        }
    }

    pub fn resize(&mut self, id: u32, size: (u16, u16)) {
        if let Some(process) = self.tool(id).and_then(|(_, run)| run.process.as_mut()) {
            process.resize(size);
        }
    }

    pub fn end(&mut self, id: u32) {
        if let Some(tool) = self.all.iter_mut().find(|t| t.id == id) {
            tool.leaves = true;
        }
    }

    /// Ends it from outside; whoever has started it hears of it. False: there is none.
    pub fn kill(&mut self, id: u32) -> bool {
        match self.all.iter_mut().find(|t| t.id == id && !t.leaves) {
            Some(tool) => {
                tool.end = Some(End { code: 137, why: Some("was ended".to_string()) });
                true
            }
            None => false,
        }
    }

    /// Call in every turn, after `cores::check` and the clerk.
    pub fn turn(&mut self) {
        if let Some(why) = cores::tool_failed() {
            // It was the kernel's part that crashed, on behalf of this one: nothing of it can be trusted.
            println!("a tool has crashed the kernel's part of it: {why}");
            if let Some(tool) = self.on.take().and_then(|(id, _)| self.all.iter_mut().find(|t| t.id == id)) {
                // SAFETY: core 3 has begun anew. What was in there is lost, not freed: nobody knows whether it is whole.
                unsafe { core::mem::forget((*tool.run).process.take()) };
                tool.end = Some(End { code: 139, why: Some(format!("has crashed: {why}")) });
            }
        }
        if self.all.is_empty() {
            return;
        }
        let now = time::micros();
        if !self.collect() {
            let (id, since) = self.on.unwrap_or_default();
            if now > since + SLICE_US || self.all.iter().any(|t| t.id == id && (t.leaves || t.end.is_some())) {
                cores::pause_tool();
            }
            return;
        }
        while let Some(i) = self.all.iter().position(|t| t.leaves) {
            free(self.all.remove(i));
        }
        for tool in &mut self.all {
            // SAFETY: as in `tool`.
            let run = unsafe { &*tool.run };
            if now > tool.share.since + 1_000_000 {
                let (spent, us) = (run.spent - tool.share.spent, now - tool.share.since);
                tool.share = Share { since: now, spent: run.spent, share: (spent * 1000 / us) as u32 };
            }
            let ready = !tool.fresh && tool.end.is_none() && (run.file.is_some() || run.process.as_ref().is_some_and(Process::is_ready));
            tool.waits = if ready { tool.waits.or(Some(now)) } else { None };
        }
        // Whoever waits for the longest time.
        let next = self.all.iter_mut().filter_map(|t| t.waits.map(|since| (since, t))).min_by_key(|(since, _)| *since);
        let Some((since, tool)) = next else { return cores::note_tools(false) };
        NOW.store(tool.run, Release);
        if cores::give_tool() {
            tool.waits = None;
            self.on = Some((tool.id, now));
            cores::note_tools(false);
        } else if now > since + WAITS_US {
            cores::note_tools(true);
        }
    }

    pub fn tasks(&self) -> impl Iterator<Item = Task> + '_ {
        self.all.iter().filter(|t| !t.leaves).map(|t| {
            let seen = !self.is_on(t.id);
            // SAFETY: as in `tool`; if core 3 has it nobody looks.
            let run = seen.then(|| unsafe { &*t.run });
            let state = if run.is_none_or(|run| run.process.as_ref().is_none_or(Process::is_ready)) { "running" } else { "waits" };
            // SAFETY: see Pool: a byte that core 3 may be writing, for people.
            let units = (0..UNITS).filter(|i| unsafe { POOL.0.get().cast::<u8>().add(*i).read_volatile() } == t.slot as u8 + 1).count();
            Task { id: Some(t.id), name: t.name.clone(), state, memory: Some((units * UNIT) as u64), spent: Some(run.map_or(t.share.spent, |run| run.spent)), share: t.share.share }
        })
    }
}

/// Core 3 isn't with it.
fn free(tool: Tool) {
    // SAFETY: made by `start`, and nobody has it any more.
    drop(unsafe { Box::from_raw(tool.run) });
    mmu::forget_tool(tool.slot);
    // SAFETY: see Pool: core 3 is with no tool.
    let pool = unsafe { &mut *POOL.0.get() };
    let mine = pool.iter_mut().filter(|unit| **unit == tool.slot as u8 + 1);
    let n = mine.map(|unit| *unit = 0).count();
    USED.fetch_sub(n, Relaxed);
}

const _: () = assert!(BASE == luneo_beam_app::BASE && UNITS <= u16::MAX as usize && PLACES * UNIT <= 1 << 30);
