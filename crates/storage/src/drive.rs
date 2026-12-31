//! One device at a socket, with one medium or several: a card reader has a unit for each kind of card.

use crate::disk::{About, Disk, Order};
use crate::extents::Extents;
use crate::port::{Answer, BLOCK, Data, Job, MOST, PAGE, Port, pages};
use crate::scsi::{Capacity, Fault, Inquiry, Patience, Scsi, Sense};
use crate::{Error, pause, words};
use alloc::{boxed::Box, format, rc::Rc, string::String, vec::Vec};
use core::cell::{Cell, RefCell};
use core::pin::Pin;
use core::task::{Context, Waker};

/// Units of one device that are looked at.
const UNITS: u8 = 8;
/// How often a unit is asked for its medium when it has nothing else to do.
const LOOK_US: u64 = 1_500_000;
/// So long a disk may take to start.
const START_US: u64 = 20_000_000;
/// Commands that take longer are worth a line in the log.
const SLOW_MS: u64 = 1000;
/// Blocks of a command that compares: every device can do that.
const PROOF: u32 = 128;
/// More aren't believed: 2^48 blocks.
const LARGEST: u64 = 1 << 48;

/// For a person who wonders about a unit without a medium that can be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Starting,
    Empty,
    Ready,
    Ejected,
    /// Why it can't be used.
    No(String),
}

#[derive(Default)]
struct Shared {
    /// Media that nobody has fetched yet.
    found: RefCell<Vec<Rc<Disk>>>,
    /// And those that are there again.
    back: RefCell<Vec<Rc<Disk>>>,
    units: RefCell<Vec<State>>,
    name: RefCell<String>,
    over: Cell<bool>,
    log: RefCell<Vec<String>>,
}

/// The media of a device that is away for a moment. Without a drive that takes them they are gone.
pub struct Kept {
    pub(crate) disks: Vec<Option<Rc<Disk>>>,
    patience: [Patience; 2],
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.disks.iter().flatten().for_each(|d| d.die(Error::Gone));
    }
}

/// Poll it all the time: a turn does very little.
pub struct Drive {
    port: Rc<Port>,
    shared: Rc<Shared>,
    disks: Rc<RefCell<Vec<Option<Rc<Disk>>>>>,
    eject: Rc<RefCell<Vec<usize>>>,
    most: Rc<Cell<usize>>,
    /// Media that were in it before, by their unit, until it is known whether they are the same.
    before: Rc<RefCell<Vec<Option<Rc<Disk>>>>>,
    patience: Rc<Cell<[Patience; 2]>>,
    flow: Pin<Box<dyn Future<Output = ()>>>,
}

struct Unit {
    lun: u8,
    inquiry: Inquiry,
    next_look: u64,
    /// Since when it isn't ready.
    since: Option<u64>,
    /// Whether the log has its answer to `sync` and to `stop`: with the first of each somebody can tell why something is lost with the power.
    said: [Cell<bool>; 2],
}

struct Flow {
    scsi: Scsi,
    port: Rc<Port>,
    shared: Rc<Shared>,
    disks: Rc<RefCell<Vec<Option<Rc<Disk>>>>>,
    eject: Rc<RefCell<Vec<usize>>>,
    /// Bytes in one command.
    most: Rc<Cell<usize>>,
    before: Rc<RefCell<Vec<Option<Rc<Disk>>>>>,
}

impl Default for Drive {
    fn default() -> Self {
        Self::new()
    }
}

impl Drive {
    pub fn new() -> Self {
        Self::with(Vec::new(), Default::default())
    }

    /// For the same device, or one that looks like it. Its media go on where they were once they have proved to be the same.
    pub fn again(mut kept: Kept) -> Self {
        Self::with(core::mem::take(&mut kept.disks), kept.patience)
    }

    fn with(before: Vec<Option<Rc<Disk>>>, patience: [Patience; 2]) -> Self {
        let (before, patience) = (Rc::new(RefCell::new(before)), Rc::new(Cell::new(patience)));
        let (port, shared, disks, eject) = (Rc::new(Port::default()), Rc::new(Shared::default()), Rc::default(), Rc::default());
        let most = Rc::new(Cell::new(MOST));
        let flow = Flow { most: Rc::clone(&most), scsi: Scsi::new(port.clone(), Rc::clone(&patience)), port: port.clone(), shared: shared.clone(), disks: Rc::clone(&disks), eject: Rc::clone(&eject), before: Rc::clone(&before) };
        let over = shared.clone();
        let flow = async move {
            let _ = flow.run().await;
            over.over.set(true);
        };
        Self { port, shared, disks, eject, most, before, patience, flow: Box::pin(flow) }
    }

    /// So many bytes in one command, for media that are found from now on.
    pub fn set_most(&self, bytes: usize) {
        self.most.set(bytes);
    }

    /// Goes on, and says what is to be done now. After a job comes its answer, before the next one.
    pub fn poll(&mut self, now: u64) -> Option<Job> {
        self.port.now.set(now);
        if !self.shared.over.get() {
            let _ = self.flow.as_mut().poll(&mut Context::from_waker(Waker::noop()));
            if self.shared.over.get() {
                return Some(Job::Restart);
            }
        }
        self.port.job.borrow_mut().take()
    }

    pub fn answer(&mut self, answer: Answer) {
        *self.port.answer.borrow_mut() = Some(answer);
    }

    /// A new medium, once for each.
    pub fn take_found(&mut self) -> Option<Rc<Disk>> {
        self.shared.found.borrow_mut().pop()
    }

    /// One that was away and goes on, once for each time.
    pub fn take_back(&mut self) -> Option<Rc<Disk>> {
        self.shared.back.borrow_mut().pop()
    }

    pub fn take_log(&mut self) -> Vec<String> {
        core::mem::take(&mut *self.shared.log.borrow_mut())
    }

    /// The media in it, by their unit.
    pub fn disks(&self) -> Vec<Option<Rc<Disk>>> {
        self.disks.borrow().clone()
    }

    pub fn states(&self) -> Vec<State> {
        self.shared.units.borrow().clone()
    }

    pub fn name(&self) -> String {
        self.shared.name.borrow().clone()
    }

    /// Nothing more goes to this medium. What was to be written should be: see `Disk::is_stored`.
    pub fn eject(&mut self, disk: &Rc<Disk>) {
        if let Some(i) = self.disks.borrow().iter().position(|d| d.as_ref().is_some_and(|d| Rc::ptr_eq(d, disk))) {
            self.eject.borrow_mut().push(i);
        }
    }

    /// The device isn't there, or has to begin anew: the end of this drive. What of its media is kept until `until` for another one: all if it is
    /// still plugged in, else only those of which something is wanted.
    pub fn keep(&mut self, is_plugged: bool, until: u64) -> Option<Kept> {
        self.shared.over.set(true);
        let mut disks = core::mem::take(&mut *self.disks.borrow_mut());
        let before = core::mem::take(&mut *self.before.borrow_mut());
        disks.resize(disks.len().max(before.len()), None);
        for (disk, before) in disks.iter_mut().zip(before) {
            *disk = disk.take().or(before);
        }
        for disk in &mut disks {
            if disk.as_ref().is_some_and(|d| is_plugged || !d.is_idle()) {
                disk.iter().for_each(|d| d.leave(until));
            } else if let Some(disk) = disk.take() {
                disk.die(Error::Gone);
            }
            disk.take_if(|d| d.why_dead().is_some());
        }
        disks.iter().any(Option::is_some).then_some(Kept { disks, patience: self.patience.get() })
    }

    /// The command that is under way had to wait for its turn.
    pub(crate) fn has_waited(&self, us: u64) {
        self.port.waited.set(us);
    }

    /// The device is gone.
    pub fn end(&mut self) {
        self.shared.over.set(true);
        self.before.borrow_mut().iter_mut().filter_map(Option::take).for_each(|d| d.die(Error::Gone));
        self.disks.borrow_mut().iter_mut().filter_map(Option::take).for_each(|d| d.die(Error::Gone));
    }
}

impl Drop for Drive {
    fn drop(&mut self) {
        self.end();
    }
}

/// The device has to begin anew.
struct Over;

fn survives<T>(result: Result<T, Fault>) -> Result<Result<T, Fault>, Over> {
    if matches!(result, Err(Fault::Dead)) { Err(Over) } else { Ok(result) }
}

impl Flow {
    fn say(&self, text: String) {
        let log = &mut *self.shared.log.borrow_mut();
        // A device that always has something new to say must not fill the memory.
        if log.len() < 32 {
            log.push(text);
        }
    }

    fn state(&self, unit: usize, state: State) {
        if let Some(s) = self.shared.units.borrow_mut().get_mut(unit)
            && *s != state
        {
            self.log_state(unit, &state);
            *s = state;
        }
    }

    fn log_state(&self, unit: usize, state: &State) {
        match state {
            State::No(why) => self.say(format!("unit {unit}: {why}")),
            state => self.say(format!("unit {unit}: {state:?}")),
        }
    }

    fn state_of(&self, unit: usize) -> Option<State> {
        self.shared.units.borrow().get(unit).cloned()
    }

    fn disk(&self, unit: usize) -> Option<Rc<Disk>> {
        self.disks.borrow().get(unit).cloned().flatten()
    }

    fn before(&self, unit: usize) -> Option<Rc<Disk>> {
        self.before.borrow().get(unit).cloned().flatten()
    }

    /// What was there before is gone for good.
    fn refuse(&self, unit: usize, why: &str) {
        if let Some(disk) = self.before.borrow_mut().get_mut(unit).and_then(Option::take) {
            self.say(format!("unit {unit}: what was in it before {why}"));
            disk.die(Error::Gone);
        }
    }

    /// Whether the medium has what `disk` knows of it: the same one, and nobody else has written to it, nor has it lost anything.
    async fn is_same(&mut self, lun: u8, mut proof: Extents) -> Result<bool, Fault> {
        let any = !proof.is_empty();
        while let Some((at, count)) = proof.run(0, PROOF) {
            let len = count as usize * BLOCK;
            let (data, done) = self.scsi.blocks(lun, at, Data::In(pages(len), len)).await;
            done?;
            let data = data.into_buffer();
            let read = |at: usize| data.get(at / (PAGE / BLOCK)).and_then(|p| p.0.as_chunks::<BLOCK>().0.get(at % (PAGE / BLOCK)));
            if proof.take(at, count).blocks().any(|(here, block)| read((here - at) as usize) != Some(block)) {
                self.say(format!("something else is in one of {count} blocks at {at}"));
                return Ok(false);
            }
        }
        Ok(any)
    }

    fn lose(&self, unit: usize, why: Error, state: State) {
        if let Some(disk) = self.disks.borrow_mut().get_mut(unit).and_then(Option::take) {
            disk.die(why);
        }
        self.state(unit, state);
    }

    async fn run(mut self) -> Result<(), Over> {
        let last = match self.port.ask(Job::Units).await {
            Answer::Units(last) => last.unwrap_or(0).min(UNITS - 1),
            _ => return Err(Over),
        };
        let mut units = Vec::new();
        for lun in 0..=last {
            let mut inquiry = None;
            for _ in 0..5 {
                match survives(self.scsi.inquiry(lun).await)? {
                    Ok(found) => {
                        inquiry = found;
                        break;
                    }
                    Err(Fault::Refused(_)) => {}
                    Err(_) => self.port.wait(100_000).await,
                }
            }
            let Some(inquiry) = inquiry else {
                self.say(format!("unit {lun} doesn't say what it is"));
                continue;
            };
            let name = words(&inquiry.name);
            if self.shared.name.borrow().is_empty() {
                *self.shared.name.borrow_mut() = name.clone();
            }
            self.say(format!("unit {lun}: {name:?}, kind {:#x}{}", inquiry.kind, if inquiry.removable { ", removable" } else { "" }));
            // Disks, and disks with fewer commands.
            let usable = matches!(inquiry.kind, 0 | 0x0E);
            self.shared.units.borrow_mut().push(if usable { State::Starting } else { State::No("not a disk".into()) });
            self.disks.borrow_mut().push(None);
            units.push(Unit { lun, inquiry, next_look: if usable { 0 } else { u64::MAX }, since: None, said: Default::default() });
        }
        let mut turn = 0;
        loop {
            let mut busy = false;
            for i in 0..units.len() {
                // In turns, so that no unit waits for another one that always has something to do.
                let unit = (turn + i) % units.len();
                busy |= self.work(&mut units[unit], unit).await?;
            }
            turn = turn.wrapping_add(1);
            let now = self.port.now.get();
            let late = self.before.borrow().iter().position(|d| d.as_ref().is_some_and(|d| d.is_overdue(now)));
            if let Some(i) = late {
                self.refuse(i, "didn't get ready in time");
            }
            // After a command the next one goes at once: it has waited for its device already.
            if !busy {
                pause().await;
            }
        }
    }

    /// True: there was a command for blocks.
    async fn work(&mut self, unit: &mut Unit, i: usize) -> Result<bool, Over> {
        let now = self.port.now.get();
        let eject = self.eject.borrow_mut().extract_if(.., |e| *e == i).count() > 0;
        if eject && self.disk(i).is_some() {
            let _ = survives(self.scsi.sync(unit.lun).await)?;
            let _ = survives(self.scsi.stop(unit.lun).await)?;
            self.lose(i, Error::Gone, State::Ejected);
            unit.next_look = now + LOOK_US;
            return Ok(false);
        }
        let Some(disk) = self.disk(i) else {
            if now >= unit.next_look {
                unit.next_look = now + LOOK_US;
                self.look(unit, i).await?;
            }
            return Ok(false);
        };
        if let Some(order) = disk.next(now) {
            unit.next_look = now + LOOK_US;
            return self.order(unit, i, &disk, order).await.map(|()| true);
        }
        if disk.why_dead().is_some() {
            self.lose(i, Error::Gone, State::No("it doesn't store anything any more".into()));
        } else if unit.inquiry.removable && now >= unit.next_look && disk.is_idle() && !disk.is_parked() {
            unit.next_look = now + LOOK_US;
            match survives(self.scsi.is_ready(unit.lun).await)? {
                Ok(()) => {}
                Err(Fault::Refused(sense)) => _ = self.look_out(i, sense),
                Err(_) => self.doubt(),
            }
        }
        Ok(false)
    }

    /// Every unit has gone through the same reset.
    fn doubt(&self) {
        self.disks.borrow().iter().flatten().for_each(|d| d.doubt());
    }

    /// Whether what the device says means that the medium isn't the same any more.
    fn look_out(&self, i: usize, sense: Sense) -> bool {
        let gone = sense.is_empty() || sense.is_changed();
        if gone {
            self.lose(i, Error::Gone, State::Empty);
        }
        gone
    }

    async fn order(&mut self, unit: &Unit, i: usize, disk: &Disk, order: Order) -> Result<(), Over> {
        let (lun, begun) = (unit.lun, self.port.now.get());
        let (what, done) = match order {
            Order::Read { at, count, data } => {
                let (data, done) = self.scsi.blocks(lun, at, Data::In(data, count as usize * BLOCK)).await;
                disk.has_read(at, count, data.into_buffer(), done.is_ok());
                (format!("reading {count} blocks at {at}"), done)
            }
            Order::Write { at, count, data } => {
                let (data, done) = self.scsi.blocks(lun, at, Data::Out(data, count as usize * BLOCK)).await;
                disk.has_written(data.into_buffer(), done.is_ok());
                (format!("writing {count} blocks at {at}"), done)
            }
            Order::Sync => {
                let done = self.scsi.sync(lun).await;
                self.tell(unit, i, 0, &done);
                let done = match done {
                    // Many don't know it, as they have no cache.
                    Err(Fault::Refused(Sense { key: Sense::ILLEGAL | 0, .. })) => Ok(()),
                    done => done,
                };
                disk.has_stored(done.is_ok());
                (String::from("storing"), done)
            }
            Order::Stop => {
                let done = self.scsi.stop(lun).await;
                self.tell(unit, i, 1, &done);
                let done = match done {
                    // Many have nothing that could stop.
                    Err(Fault::Refused(_)) => Ok(()),
                    done => done,
                };
                // Nobody waits for one that fails at that.
                disk.has_stopped();
                (String::from("stopping"), done)
            }
            Order::Start => {
                let _ = survives(self.scsi.start(lun).await)?;
                let end = begun + START_US;
                while let Err(why) = survives(self.scsi.is_ready(lun).await)? {
                    if self.port.now.get() >= end {
                        self.say(format!("unit {i}: it stopped and doesn't start again: {why:x?}"));
                        self.lose(i, Error::Gone, State::Empty);
                        return Ok(());
                    }
                    self.port.wait(100_000).await;
                }
                // Meanwhile somebody may have put another one in.
                let marks = disk.marks();
                if !marks.is_empty() && !matches!(survives(self.is_same(lun, marks).await)?, Ok(true)) {
                    self.lose(i, Error::Gone, State::Empty);
                    return Ok(());
                }
                disk.has_started();
                (String::from("starting"), Ok(()))
            }
        };
        let ms = (self.port.now.get() - begun).saturating_sub(self.port.waited.get()) / 1000;
        let Err(fault) = done else {
            if ms >= SLOW_MS {
                self.say(format!("unit {i}: {what} took {ms} ms"));
            }
            return Ok(());
        };
        match self.scsi.lost.take() {
            Some(lost) => self.say(format!("unit {i}: {what}: {fault:?}, {lost:?}")),
            None => self.say(format!("unit {i}: {what}: {fault:x?}")),
        }
        if fault == Fault::Dead {
            return Err(Over);
        }
        self.doubt();
        if let Fault::Refused(sense) = fault {
            if self.look_out(i, sense) {
                return Ok(());
            }
            if sense.key == Sense::PROTECTED {
                disk.die(Error::Protected);
            }
            if sense.is_passing() {
                self.port.wait(100_000).await;
            }
        }
        Ok(())
    }

    fn tell(&self, unit: &Unit, i: usize, which: usize, done: &Result<(), Fault>) {
        if !unit.said[which].replace(true) {
            let what = ["SYNCHRONIZE CACHE", "STOP"][which];
            match done {
                Ok(()) => self.say(format!("unit {i}: {what}: done")),
                Err(Fault::Refused(s)) => self.say(format!("unit {i}: {what}: refused, {}/{:02x}/{:02x}", s.key, s.code, s.more)),
                Err(why) => self.say(format!("unit {i}: {what}: {why:?}")),
            }
        }
    }

    /// Looks for a medium in a unit that has none.
    async fn look(&mut self, unit: &mut Unit, i: usize) -> Result<(), Over> {
        let ejected = self.state_of(i) == Some(State::Ejected);
        let now = self.port.now.get();
        match survives(self.scsi.is_ready(unit.lun).await)? {
            Err(Fault::Refused(sense)) if sense.is_empty() => {
                self.state(i, State::Empty);
                unit.since = None;
                return Ok(());
            }
            // Whoever wants it again pulls it out first.
            _ if ejected => return Ok(()),
            // It was stopped, and its power stayed on.
            Err(Fault::Refused(sense)) if sense.is_stopped() => {
                let _ = survives(self.scsi.start(unit.lun).await)?;
                unit.next_look = now;
                if now >= *unit.since.get_or_insert(now) + START_US {
                    unit.next_look = now + LOOK_US;
                    self.state(i, State::No("it doesn't get ready".into()));
                }
                return Ok(());
            }
            Ok(()) => unit.since = None,
            Err(_) => {
                self.doubt();
                // Others go on meanwhile.
                if now < *unit.since.get_or_insert(now) + START_US {
                    unit.next_look = now + 100_000;
                } else {
                    self.state(i, State::No("it doesn't get ready".into()));
                }
                return Ok(());
            }
        }
        let capacity = match survives(self.scsi.capacity(unit.lun).await)? {
            Ok(Some(c)) => c,
            _ => {
                self.state(i, State::No("it doesn't say how large it is".into()));
                return Ok(());
            }
        };
        let blocks = match capacity {
            Capacity { block: 512, blocks: blocks @ 1..LARGEST } => blocks,
            Capacity { block: 512, blocks } => {
                self.state(i, State::No(format!("a size that can't be: {blocks} blocks")));
                return Ok(());
            }
            Capacity { block, .. } => {
                self.state(i, State::No(format!("sectors of {block} bytes can't be read, only of 512")));
                return Ok(());
            }
        };
        let Ok(protected) = survives(self.scsi.is_protected(unit.lun).await)? else { return Ok(()) };
        let about = About { name: words(&unit.inquiry.name), blocks, protected };
        if let Some(before) = self.before(i) {
            let is_same = before.about == about && match survives(self.is_same(unit.lun, before.proof()).await)? {
                Ok(is_same) => is_same,
                Err(_) => {
                    // Until it is overdue.
                    unit.next_look = now + 100_000;
                    return Ok(());
                }
            };
            if is_same && before.why_dead().is_none() {
                self.say(format!("unit {i}: the same as before, goes on with {} KB that aren't stored yet", before.unsaved().div_ceil(2)));
                before.come_back();
                self.before.borrow_mut()[i] = None;
                if let Some(place) = self.disks.borrow_mut().get_mut(i) {
                    *place = Some(before.clone());
                }
                self.state(i, State::Ready);
                self.shared.back.borrow_mut().push(before);
                return Ok(());
            }
            self.refuse(i, "isn't there any more");
        }
        let disk = Rc::new(Disk::new(about, self.most.get()));
        self.say(format!("unit {i}: {} MB{}", blocks * BLOCK as u64 / 1_000_000, if protected { ", write protected" } else { "" }));
        self.state(i, State::Ready);
        if let Some(place) = self.disks.borrow_mut().get_mut(i) {
            *place = Some(disk.clone());
        }
        self.shared.found.borrow_mut().push(disk);
        Ok(())
    }
}
