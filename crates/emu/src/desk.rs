//! A guest at work: understands what it is asked (`ask.rs`), does it with its machine and says what came of it (`answer.rs`). The same for one
//! that is built in and for one from a file. It touches nothing but its own memory and what it is asked.

use alloc::{string::ToString, vec, vec::Vec};
use core::task::{Poll, ready};
use luneo_beam_home::Fault;
use luneo_beam_proto::Sample;

use crate::answer::{Answer, Facts, Report, put_slice};
use crate::ask::{Ask, Look, Start};
use crate::{Crew, DRIVES, Emulator, Error, Game, Input, Inside, Known, Progress, Told, Wish, Zone};

/// While a system starts, it computes pictures without sound for so long at a time.
const FAST_US: u64 = 14_000;

/// What a guest has beside its memory.
pub trait Host {
    /// One of its two pictures. `None`: not so large.
    fn canvas(&self, side: usize, pixels: usize) -> Option<&'static mut [u32]>;
    fn micros(&self) -> u64;
    /// Bytes of memory that are in use.
    fn used(&self) -> usize;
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
}

impl Desk {
    /// Of a guest that knows these systems.
    pub fn new(known: Known) -> Self {
        Self { known, machine: None, sound: Vec::new(), count: 0, wish: None, waits: false, content: false }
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
            Ask::Picture { .. } => core::mem::take(&mut self.sound),
            _ => Vec::new(),
        };
        let report = Report { done, video: machine.map(|m| m.video()), count: self.count, sound, wish: self.wish.take(), content: self.content, facts: machine.map(facts).unwrap_or_default(), used: host.used() };
        report.put(out);
        self.sound = report.sound;
        if let (Ask::Keep(_), Some(machine)) = (ask, &mut self.machine) {
            put_state(machine.save_state(), out);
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
                return Ok(resumed);
            }
            Ask::Restore(state) => {
                self.machine.as_mut().map_or(Ok(()), |m| m.load_state(state))?;
                self.waits = false;
            }
            Ask::Keep(side) => self.draw(*side, host),
            Ask::Serve(told) => {
                self.tell(told.as_ref());
                self.ask();
            }
            Ask::Picture { input, rate, drive_sound, side, told } => {
                self.machine.iter_mut().for_each(|m| m.set_drive_sound(*drive_sound));
                self.picture(input, *rate, *side, told.as_ref(), host);
            }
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
        self.draw(side, host);
        self.ask();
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

    fn draw(&mut self, side: usize, host: &dyn Host) {
        let Some(machine) = &self.machine else { return };
        let video = machine.video();
        let picture = host.canvas(side, video.width * video.height).expect("a picture that can't be");
        for (y, line) in picture.chunks_exact_mut(video.width).enumerate() {
            machine.line(y, line);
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
        drives: machine.drives().min(DRIVES), inside: core::array::from_fn(|i| machine.disk(i)), has_disk: machine.has_disk(), screen: machine.screen(),
        over: *progress == Progress::Over, file: machine.file().map(str::to_string), options: core::array::from_fn(|i| machine.option(i)),
    }
}
