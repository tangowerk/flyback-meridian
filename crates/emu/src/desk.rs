//! A guest at work: understands what it is asked (`ask.rs`), does it with its machine and says what came of it (`answer.rs`). The same for one
//! from a file and for the one that kernels for tests have in themselves. It touches nothing but its own memory and what it is asked.

use alloc::{string::ToString, vec, vec::Vec};
use core::task::{Poll, ready};
use flyback_home::Fault;
use flyback_proto::Sample;

use crate::answer::{Answer, Facts, LARGEST_PICTURE, Report, put_slice};
use crate::ask::{Ask, CanGoBack, Look, Ran, Run, Start};
use crate::lace::weave;
use crate::rewind::Ring;
use crate::{Crew, DRIVES, Emulator, Error, Field, Game, Input, Inside, Known, Progress, Told, Video, Wish, Zone};

/// While a system starts, it computes pictures without sound for so long at a time.
const FAST_US: u64 = 14_000;
/// A mark to go back to after so many pictures: with one shown for each picture of the display it goes back twice as fast as it went on.
const MARK_EVERY: u32 = 2;
/// If a picture leaves no time for a mark the next one may, but at last there has to be one.
const MARK_AT_LAST: u32 = 12;
/// Memory for marks at most, if the host doesn't say more, and at least, and what is left to the machine, which needs more now and then: for a state, or when it writes to a disk.
pub const RING: usize = 10 << 20;
const RING_LEAST: usize = 1 << 20;
const LEFT: usize = 8 << 20;
/// So many samples lead from what was heard before to what isn't its continuation, or it would click.
const JOIN: i32 = 256;

/// What a guest has beside its memory.
pub trait Host {
    /// One of its two pictures. `None`: not so large.
    fn canvas(&self, side: usize, pixels: usize) -> Option<&'static mut [u32]>;
    fn micros(&self) -> u64;
    /// Bytes of memory that are in use.
    fn used(&self) -> usize;
    /// How many it could still get.
    fn free(&self) -> usize;
    /// How many of them marks to go back to may take at most.
    fn for_marks(&self) -> usize {
        RING
    }
    /// Who helps with a picture.
    fn crew(&self) -> &dyn Crew;
    /// Memory that code may run from, for the machine that is loaded, if there is any.
    fn zone(&self) -> Option<Zone> {
        None
    }
}

/// Behind the little that is in `out`. Without a second copy, if the state has left room for that: a computer's is as large as its memory.
fn put_state(mut state: Vec<u8>, out: &mut Vec<u8>) {
    state.len().put(out);
    if state.capacity() - state.len() < out.len() {
        out.extend(state);
    } else {
        state.splice(..0, out.drain(..));
        *out = state;
    }
}

/// What a guest has in its memory.
pub struct Desk {
    known: Known,
    machine: Option<Emulator>,
    sound: Vec<Sample>,
    /// Pictures computed for the last question.
    count: u32,
    wish: Option<Wish>,
    /// For an answer: until then it asks for nothing else.
    waits: bool,
    content: bool,
    /// To go back.
    ring: Option<Ring>,
    ran: Ran,
    /// Pictures since the last mark.
    since: u32,
    /// Samples that the sound is ahead, as long as it goes fast: pictures are done later in their time then.
    ahead: usize,
    /// Of a sample, when only some of the pictures are heard, in ticks of the machine.
    samples: u64,
    /// One picture more, and to draw the last one, in microseconds.
    step_us: u32,
    draw_us: u32,
    /// With pictures ahead the work for one takes longer than half its time.
    is_long: bool,
    /// The last sample that was heard, and whether the next one isn't its continuation.
    heard: Sample,
    is_apart: bool,
    /// The side with the last picture, if that was put together of two fields: which one was the new one, and whether the other one was there, too.
    woven: Option<(usize, Field, bool)>,
}

impl Desk {
    /// Of a guest that knows these systems.
    pub fn new(known: Known) -> Self {
        Self { known, machine: None, sound: Vec::new(), count: 0, wish: None, waits: false, content: false, ring: None, ran: Ran::default(), since: 0, ahead: 0, samples: 0, step_us: 0, draw_us: 0, is_long: false, heard: [0; 2], is_apart: false, woven: None }
    }

    /// `out` is empty, and has the answer then.
    pub fn answer(&mut self, asked: &[u8], host: &dyn Host, out: &mut Vec<u8>) {
        match &Ask::whole(asked).expect("a question that it doesn't know") {
            Ask::State => match &mut self.machine {
                Some(machine) => {
                    true.put(out);
                    put_state(machine.save_state(), out);
                }
                None => false.put(out),
            },
            Ask::Look(look) => match &mut self.machine {
                Some(machine) => {
                    true.put(out);
                    inside(machine.inside(), look, out);
                }
                None => false.put(out),
            },
            Ask::Insert { drive, disk } => {
                let drives = |m: &Emulator| core::array::from_fn::<_, DRIVES, _>(|i| m.disk(i));
                self.machine.as_mut().map(|m| (m.insert(*drive, *disk), drives(m))).put(out);
            }
            Ask::Changes { system, state } => {
                let changes = Emulator::changes_known(self.known, *system, state);
                changes.is_some().put(out);
                changes.iter().for_each(|c| put_slice(c, out));
            }
            ask => self.report(ask, host, out),
        }
    }

    fn report(&mut self, ask: &Ask, host: &dyn Host, out: &mut Vec<u8>) {
        self.count = 0;
        let done = self.do_it(ask, host);
        let machine = self.machine.as_ref();
        let sound = match ask {
            Ask::Picture { .. } | Ask::Run(_) => core::mem::take(&mut self.sound),
            _ => Vec::new(),
        };
        let lines = 1 + self.woven.is_some() as usize;
        let video = machine.map(|m| m.video()).map(|v| Video { height: lines * v.height, ..v });
        let report = Report { done: done.map_err(Into::into), video, count: self.count, sound, wish: self.wish.take(), content: self.content, facts: machine.map(facts).unwrap_or_default(), used: host.used() };
        report.put(out);
        self.sound = report.sound;
        if let Ask::Run(_) = ask {
            self.ran.put(out);
        }
        match (ask, &mut self.machine) {
            (Ask::Keep(_, false), Some(machine)) => put_state(machine.save_state(), out),
            // Nothing of it moves again: it goes where it is to be, and its length in front is known behind it.
            (Ask::Keep(_, true), Some(machine)) => {
                let at = out.len();
                0usize.put(out);
                let begin = out.len();
                machine.add_state(out);
                let mut len = Vec::new();
                (out.len() - begin).put(&mut len);
                out[at..begin].copy_from_slice(&len);
            }
            _ => {}
        }
    }

    /// True: the machine goes on from a state.
    fn do_it(&mut self, ask: &Ask, host: &dyn Host) -> Result<bool, Error> {
        match ask {
            Ask::Load(start) => {
                let (mut machine, resumed) = begin(self.known, start)?;
                if let Some(zone) = host.zone() {
                    machine.translate_into(zone);
                }
                self.machine = Some(machine);
                // Nobody goes back into another machine.
                (self.ring, self.ran, self.since, self.ahead, self.step_us, self.is_long, self.is_apart, self.woven) = (None, Ran::default(), 0, 0, 0, false, false, None);
                return Ok(resumed);
            }
            Ask::Restore(state) => {
                self.machine.as_mut().map_or(Ok(()), |m| m.load_state(state))?;
                (self.waits, self.woven) = (false, None);
            }
            Ask::Keep(side, _) => self.draw_again(*side, host),
            Ask::Serve(told) => {
                self.tell(told.as_ref());
                self.ask();
            }
            Ask::Picture { input, rate, drive_sound, side, told } => {
                self.machine.iter_mut().for_each(|m| m.set_drive_sound(*drive_sound));
                self.picture(input, *rate, *side, told.as_ref(), host);
            }
            Ask::Run(run) => return self.run(run, host).map(|()| false),
            Ask::State | Ask::Look(_) | Ask::Insert { .. } | Ask::Changes { .. } => {}
        }
        Ok(false)
    }

    fn picture(&mut self, input: &Input, rate: u32, side: usize, told: Option<&Told>, host: &dyn Host) {
        let start = host.micros();
        self.sound.clear();
        self.tell(told);
        let Some(machine) = &mut self.machine else { return };
        loop {
            let fast = *machine.progress() == Progress::Starting;
            machine.set_sound_rate(if fast { 0 } else { rate });
            machine.run_frame_with(input, &mut self.sound, host.crew());
            self.count += 1;
            if !fast || host.micros() > start + FAST_US {
                break;
            }
        }
        self.draw(side, false, host);
        self.ask();
    }

    /// Pictures in another way. The sound is always that of one picture, so that nobody's clock notices.
    fn run(&mut self, run: &Run, host: &dyn Host) -> Result<(), Error> {
        let start = host.micros();
        let since = || (host.micros() - start) as u32;
        self.sound.clear();
        self.tell(run.told.as_ref());
        self.ran.back = 0;
        let Some(machine) = &mut self.machine else { return Ok(()) };
        machine.set_drive_sound(run.drive_sound);
        if run.back > 0 && let Some(gone) = self.ring.as_mut().and_then(|ring| ring.back(run.back, machine)) {
            let gone = gone?;
            machine.went_back();
            (self.ran.back, self.ran.back_us, self.since) = (gone + self.since, since(), 0);
            know(&mut self.ran, self.ring.as_ref());
            // What it had asked for was for the machine as it was.
            self.waits = false;
        }
        let fast = run.fast && run.back == 0;
        // A mark that can't wait for another turn needs its time, too.
        let time = run.time.saturating_sub(if run.marks && self.since >= MARK_AT_LAST / 2 { self.ran.mark_us } else { 0 });
        // Quickly longer, slowly shorter: rather too much time than too little.
        let longer = |us: &mut u32, now: u32| *us = now.max(*us - *us / 64);
        let last = loop {
            // Who can't be sure of time for another one takes this one for the last, which is the only one to be heard. It takes longer for that.
            let before = since();
            let quiet = if self.ran.quiet_us > 0 { self.ran.quiet_us } else { self.ran.loud_us };
            let is_last = !fast || self.waits || *machine.progress() != Progress::Running || before + quiet + self.ran.loud_us > time;
            machine.set_sound_rate(if is_last { run.rate } else { 0 });
            let later = run.later.get(..self.count as usize).map_or(run.later.last(), |before| before.last());
            machine.run_frame_with(later.unwrap_or(&run.input), &mut self.sound, host.crew());
            self.count += 1;
            self.since += 1;
            if self.wish.is_none() && !self.waits {
                self.wish = machine.wants();
                self.waits = self.wish.is_some();
            }
            if is_last {
                if fast && self.count == 1 {
                    // Nobody measures what isn't tried: one that took long once must not end it for good.
                    self.ran.quiet_us -= self.ran.quiet_us.div_ceil(64);
                }
                break before;
            }
            // More than there is time for says no more than that.
            longer(&mut self.ran.quiet_us, (since() - before).min(run.time));
        };
        if fast && self.count > 1 {
            let video = machine.video();
            // Who begins to listen anew hears a sample more or less, and in the long run that would be a gap.
            let samples = run.rate as u64 * video.ticks as u64 + self.samples;
            self.samples = samples % video.clock.max(1) as u64;
            let last = self.sound.last().copied().unwrap_or_default();
            self.sound.resize((samples / video.clock.max(1) as u64).min(run.rate as u64) as usize, last);
        }
        let loud = since() - last;
        self.content = !self.waits;
        if run.back > 0 || self.count != 1 {
            // What is there is no longer the field before.
            self.woven = None;
        }
        let ahead = self.run_ahead(run, start, host)?;
        // Given at once and taken back at once, so that sound and picture belong together again when it is over.
        let ahead = if fast || ahead { run.rate as usize / 100 } else { 0 };
        if ahead > self.ahead {
            self.sound.resize(self.sound.len() + ahead - self.ahead, self.sound.last().copied().unwrap_or_default());
            self.ahead = ahead;
        } else {
            let less = (self.ahead - ahead).min(self.sound.len() / 2);
            self.sound.drain(..less);
            self.ahead -= less;
        }
        self.join(if run.back > 0 { 0 } else if fast { 1 } else { 2 });
        if self.ran.ahead > 0 {
            longer(&mut self.ran.loud_us, loud);
            return Ok(());
        }
        self.draw(run.side, run.weave, host);
        longer(&mut self.ran.loud_us, since() - last);
        if run.marks && run.back == 0 {
            self.mark(run.time.saturating_sub(since()), host);
        }
        Ok(())
    }

    /// Shows a picture of later, and comes back. True: a picture takes so long that the sound needs more in reserve. `start`: when this question began.
    fn run_ahead(&mut self, run: &Run, start: u64, host: &dyn Host) -> Result<bool, Error> {
        (self.ran.ahead, self.ran.is_short) = (0, false);
        if run.ahead == 0 || run.fast || run.back > 0 {
            self.is_long = false;
            return Ok(false);
        }
        // What it waits for comes before the next picture, which is another one with it.
        if self.machine.as_ref().is_none_or(|m| self.waits && !m.is_on_the_phone() || *m.progress() != Progress::Running) || !self.has_ring(host) {
            return Ok(self.is_long);
        }
        let begin = host.micros();
        if self.step_us == 0 {
            self.step_us = self.ran.loud_us;
        }
        // Soon forgotten: a single picture that takes long is no reason to do without for a second. One that is late is seen, but the sound has enough.
        let shorter = self.step_us - self.step_us / 8;
        let needs = self.ran.mark_us + run.ahead * self.step_us + self.ran.back_us + self.draw_us;
        if (begin - start) as u32 + needs > run.time {
            self.ran.is_short = true;
            self.step_us = shorter;
            return Ok(self.is_long);
        }
        let (Some(machine), Some(ring)) = (&mut self.machine, &mut self.ring) else { return Ok(false) };
        if !ring.mark(self.since, machine) {
            self.ran.can = CanGoBack::Never;
            return Ok(false);
        }
        self.since = 0;
        know(&mut self.ran, Some(ring));
        let mut now = host.micros();
        let mut took = || (host.micros() - core::mem::replace(&mut now, host.micros())) as u32;
        (self.ran.can, self.ran.mark_us) = (CanGoBack::Yes, (host.micros() - begin) as u32);
        let mut most = 0;
        for _ in 0..run.ahead {
            machine.run_ahead(&run.input, host.crew());
            most = most.max(took());
        }
        self.step_us = most.max(shorter);
        // What is said of the picture, and so of its field, is of this one: a machine that goes back keeps what it shows.
        self.draw(run.side, run.weave, host);
        self.draw_us = took();
        let (Some(machine), Some(ring)) = (&mut self.machine, &mut self.ring) else { return Ok(false) };
        if let Some(gone) = ring.back(0, machine) {
            gone?;
        }
        self.ran.back_us = took();
        self.ran.ahead_us = (host.micros() - begin) as u32;
        self.is_long |= (host.micros() - start) as u32 > run.time / 2;
        self.ran.ahead = run.ahead;
        Ok(self.is_long)
    }

    /// Makes something of the sound that can be heard behind the sound of before, of half its loudness for one and none for 0.
    fn join(&mut self, half: i32) {
        let is_apart = core::mem::replace(&mut self.is_apart, half != 2);
        if half != 2 {
            self.sound.iter_mut().flatten().for_each(|s| *s = (*s as i32 * half / 2) as i16);
        }
        let Some(first) = self.sound.first().copied() else { return };
        if is_apart || self.is_apart {
            let off = [0, 1].map(|i| self.heard[i] as i32 - first[i] as i32);
            for (sample, left) in self.sound.iter_mut().zip((0..JOIN).rev()) {
                *sample = [0, 1].map(|i| (sample[i] as i32 + off[i] * left / JOIN).clamp(i16::MIN.into(), i16::MAX.into()) as i16);
            }
        }
        self.heard = self.sound.last().copied().unwrap_or_default();
    }

    fn mark(&mut self, left: u32, host: &dyn Host) {
        let is_time = self.since >= MARK_EVERY && (left > self.ran.mark_us || self.since >= MARK_AT_LAST);
        if !is_time || matches!(self.ran.can, CanGoBack::Never | CanGoBack::NoRoom) {
            return;
        }
        let start = host.micros();
        if self.machine.as_ref().is_none_or(|m| *m.progress() != Progress::Running) || !self.has_ring(host) {
            return;
        }
        let (Some(machine), Some(ring)) = (&mut self.machine, &mut self.ring) else { return };
        ring.mark(self.since, machine);
        self.since = 0;
        know(&mut self.ran, Some(ring));
        (self.ran.can, self.ran.mark_us) = (CanGoBack::Yes, (host.micros() - start) as u32);
    }

    /// Not in the picture in which it is made: that was enough for one.
    fn has_ring(&mut self, host: &dyn Host) -> bool {
        if self.ring.is_some() || matches!(self.ran.can, CanGoBack::Never | CanGoBack::NoRoom) {
            return self.ring.is_some();
        }
        let Some(machine) = &mut self.machine else { return false };
        // It is made of what is free now, once for all.
        let mut first = Vec::new();
        if !machine.mark(&mut first) {
            self.ran.can = CanGoBack::Never;
            return false;
        }
        let memory = machine.memory().map_or(0, |m| size_of_val(m.words));
        let mut size = host.free().saturating_sub(LEFT + 2 * first.len() + memory).min(host.for_marks());
        // What is free may be in pieces.
        while size >= RING_LEAST && self.ring.is_none() {
            self.ring = Ring::new(size);
            size /= 2;
        }
        if self.ring.is_none() {
            self.ran.can = CanGoBack::NoRoom;
        }
        false
    }

    fn tell(&mut self, told: Option<&Told>) {
        if let (Some(told), Some(machine)) = (told, &mut self.machine) {
            machine.told(told);
            self.waits = false;
        }
    }

    fn ask(&mut self) {
        // The kernel has fetched the last one.
        self.wish = self.machine.as_mut().filter(|_| !self.waits).and_then(|m| m.wants());
        self.waits |= self.wish.is_some();
        self.content = !self.waits;
    }

    /// `whole`: a field gets the lines of the one before, or its own ones twice if it is the first.
    fn draw(&mut self, side: usize, whole: bool, host: &dyn Host) {
        let before = self.woven.take().filter(|b| b.0 != side);
        let Some(machine) = &self.machine else { return };
        let Video { width, height, .. } = machine.video();
        let field = machine.field().filter(|_| whole && 2 * height <= LARGEST_PICTURE.1);
        let lines = 1 + field.is_some() as usize;
        let picture = host.canvas(side, lines * width * height).expect("a picture that can't be");
        machine.whole(&mut picture[..width * height], host.crew());
        if let Some(field) = field {
            // The same field again, as when one is left out: the other lines are only good if they were of the other one.
            let before = before.filter(|(_, last, is_whole)| *is_whole || *last != field).and_then(|b| host.canvas(b.0, picture.len()));
            weave(picture, width, field, before.as_deref());
            self.woven = Some((side, field, before.is_some()));
        }
        self.ran.field = machine.field();
    }

    /// The last picture on the other side: the machine itself may only know a half of it.
    fn draw_again(&mut self, side: usize, host: &dyn Host) {
        let (Some((woven, ..)), Some(machine)) = (self.woven, &self.machine) else { return self.draw(side, false, host) };
        let Video { width, height, .. } = machine.video();
        if let (Some(from), Some(to)) = (host.canvas(woven, 2 * width * height), host.canvas(side, 2 * width * height)) && woven != side {
            to.copy_from_slice(from);
        }
    }

    /// Lets the probe damage its answer.
    #[cfg(feature = "probe")]
    pub fn spoil(&mut self, answer: &mut Vec<u8>) {
        if let Some(machine) = &mut self.machine {
            machine.spoil(answer);
        }
    }
}

fn know(ran: &mut Ran, ring: Option<&Ring>) {
    if let Some(ring) = ring {
        (ran.pictures, ran.marks, ran.bytes) = (ring.pictures(), ring.len() as u32, ring.bytes() as u32);
    }
}

/// True: it goes on from a state.
fn begin(known: Known, start: &Start) -> Result<(Emulator, bool), Error> {
    let (system, roms) = (start.system, start.roms());
    let game = Game { name: start.name, disks: &start.disks, first: start.first, options: &start.options };
    let load = |changes| Emulator::load_known(known, system, &game, &roms, 0, changes);
    if let Some(state) = start.state {
        let mut machine = load(None)?;
        if machine.load_state(state).is_ok() {
            // With another file they may have been changed since.
            start.options.iter().enumerate().filter(|_| system.is_for_files()).for_each(|(i, value)| machine.set_option(i, *value));
            return Ok((machine, true));
        }
    }
    // From another version of the emulator, perhaps: then at least the disk is as it was.
    let changes = start.changes.or_else(|| Emulator::changes_known(known, system, start.state?));
    match load(changes) {
        Err(Error::Changes) => load(None),
        loaded => loaded,
    }.map(|m| (m, false))
}

fn inside(inside: &mut dyn Inside, look: &Look, out: &mut Vec<u8>) {
    let read = |inside: &mut dyn Inside, path: &str, from: u64, len: usize| -> Poll<Result<Vec<u8>, Fault>> {
        let mut data = vec![0; len];
        let n = ready!(inside.read(path, from, &mut data))?;
        data.truncate(n);
        Poll::Ready(Ok(data))
    };
    match *look {
        Look::List(path) => inside.list(path).put(out),
        Look::Entry(path) => inside.entry(path).put(out),
        Look::Read { path, from, len } => read(inside, path, from, len).put(out),
        Look::Write { path, from, data } => inside.write(path, from, data).put(out),
        Look::Remove(path) => inside.remove(path).put(out),
        Look::Rename { from, to } => inside.rename(from, to).put(out),
        Look::Room(path) => inside.room(path).put(out),
    }
}

/// How its machine is.
fn facts(machine: &Emulator) -> Facts {
    let progress = machine.progress();
    Facts {
        starting: *progress == Progress::Starting,
        failed: match progress {
            Progress::Failed(why) => Some(why.clone()),
            _ => None,
        },
        drives: machine.drives().min(DRIVES), inside: core::array::from_fn(|i| machine.disk(i)), has_disk: machine.has_disk(), screen: machine.screen().map(Into::into),
        over: *progress == Progress::Over, stuck: machine.is_stuck(), file: machine.file().map(str::to_string), options: core::array::from_fn(|i| machine.option(i)),
    }
}
