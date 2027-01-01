//! What a guest is asked, as bytes. What an app of somebody else is asked as well is in crates/flyback-app, `ask.rs`, and this has to be the same byte by
//! byte (its tests/same.rs): here systems and ROMs are those of our own lists, there names and numbers.

use alloc::vec::Vec;

pub use flyback_app::ask::{CanGoBack, Look, MOST_READ, Ran, Run};
use flyback_app::ask::{many, maybe, put_maybe, slice, text};

use crate::answer::{Answer, Bytes, all_roms, put_slice};
use crate::{Input, Rom, Roms, System, Told};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask<'a> {
    /// Answer: a `Report`. All the others up to `Restore`, too.
    Load(Start<'a>),
    /// Into the picture on this side.
    Picture { input: Input, rate: u32, drive_sound: usize, side: usize, told: Option<Told> },
    /// Only the answer to its wish and the next one.
    Serve(Option<Told>),
    /// The state comes behind the report, as `put_slice` has it, and the picture on this side is that of the state. True: quickly, its sum may be
    /// missing.
    Keep(usize, bool),
    Restore(&'a [u8]),
    /// `Option<Vec<u8>>`, without a picture.
    State,
    /// `Option<Answer<T>>`, see `Look`.
    Look(Look<'a>),
    /// `Option<(bool, [Option<usize>; DRIVES])>`: whether it could be done, and what is in the drives.
    Insert { drive: usize, disk: Option<usize> },
    /// `Option<Vec<u8>>`: what was written to the disks, out of a state.
    Changes { system: System, state: &'a [u8] },
    /// Like `Picture`: more than one picture, or one of before. Behind the report comes a `Ran`.
    Run(Run),
}

/// All that a machine starts with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start<'a> {
    pub system: System,
    pub name: &'a str,
    /// In their order, and which one it starts with.
    pub disks: Vec<&'a [u8]>,
    pub first: usize,
    pub options: Vec<usize>,
    pub roms: Vec<(&'static Rom, &'a [u8])>,
    /// A state to go on from.
    pub state: Option<&'a [u8]>,
    /// What the game wrote to its disk.
    pub changes: Option<&'a [u8]>,
    /// What somebody has typed behind its name, or a link. Only for an app that says it takes them.
    pub words: &'a str,
}

impl Start<'_> {
    pub fn roms(&self) -> Roms {
        let mut roms = Roms::default();
        self.roms.iter().for_each(|(rom, data)| roms.put(rom, data));
        roms
    }
}

fn system(from: &mut Bytes) -> Option<System> {
    let name = text(from)?;
    System::ALL.iter().copied().find(|s| s.about().name == name)
}

impl<'a> Ask<'a> {
    /// About how many bytes `put` writes, never less.
    pub fn len(&self) -> usize {
        const REST: usize = 4 << 10;
        let told = |told: &Option<Told>| match told {
            Some(Told::Names(names)) => names.iter().map(|(name, _)| name.len() + 16).sum(),
            Some(Told::Read(data) | Told::Taken(data, _)) => data.len(),
            Some(Told::Notes(text) | Told::Failed(text) | Told::Words(text)) => text.len(),
            Some(Told::Journal { note, .. }) => note.len(),
            Some(Told::Given { path, .. }) => path.len(),
            Some(Told::Knows(endings)) => endings.iter().map(|e| e.len() + 8).sum(),
            _ => 0,
        };
        REST + match self {
            Ask::Load(start) => {
                let slices = start.disks.iter().copied().chain(start.roms.iter().map(|r| r.1)).chain(start.state).chain(start.changes);
                start.name.len() + start.words.len() + 8 + slices.map(|s| s.len() + 16).sum::<usize>() + start.options.len() * 8
            }
            Ask::Picture { told: t, .. } | Ask::Serve(t) => told(t),
            Ask::Run(run) => told(&run.told) + run.later.len() * 64,
            Ask::Restore(state) | Ask::Changes { state, .. } => state.len(),
            Ask::Look(Look::Write { path, data, .. }) => path.len() + data.len(),
            Ask::Look(Look::Rename { from, to }) => from.len() + to.len(),
            Ask::Look(Look::List(path) | Look::Entry(path) | Look::Remove(path) | Look::Room(path) | Look::Read { path, .. }) => path.len(),
            Ask::Keep(..) | Ask::State | Ask::Insert { .. } => 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn put(&self, out: &mut Vec<u8>) {
        match self {
            Ask::Load(start) => {
                out.push(0);
                start.put(out);
            }
            Ask::Picture { input, rate, drive_sound, side, told } => {
                out.push(1);
                input.put(out);
                rate.put(out);
                [*drive_sound, *side].put(out);
                told.put(out);
            }
            Ask::Serve(told) => {
                out.push(2);
                told.put(out);
            }
            Ask::Keep(side, later) => {
                out.push(3);
                side.put(out);
                later.put(out);
            }
            Ask::Restore(state) => {
                out.push(4);
                put_slice(state, out);
            }
            Ask::State => out.push(5),
            Ask::Look(look) => {
                out.push(6);
                look.put(out);
            }
            Ask::Insert { drive, disk } => {
                out.push(7);
                drive.put(out);
                disk.put(out);
            }
            Ask::Changes { system, state } => {
                out.push(8);
                put_slice(system.about().name.as_bytes(), out);
                put_slice(state, out);
            }
            Ask::Run(Run { input, later, rate, drive_sound, side, told, time, fast, marks, back, ahead, weave }) => {
                out.push(9);
                input.put(out);
                later.len().put(out);
                later.iter().for_each(|i| i.put(out));
                [*rate, *time, *back, *ahead].put(out);
                [*drive_sound, *side].put(out);
                [*fast, *marks, *weave].put(out);
                told.put(out);
            }
        }
    }

    /// All of `bytes`, and nothing more.
    pub fn whole(bytes: &'a [u8]) -> Option<Self> {
        let mut from = Bytes::new(bytes);
        Self::get(&mut from).filter(|_| from.is_empty())
    }

    fn get(from: &mut Bytes<'a>) -> Option<Self> {
        Some(match from.byte()? {
            0 => Ask::Load(Start::get(from)?),
            1 => {
                let (input, rate) = (Input::get(from)?, u32::get(from)?);
                let [drive_sound, side] = Answer::get(from)?;
                Ask::Picture { input, rate, drive_sound, side, told: Answer::get(from)? }
            }
            2 => Ask::Serve(Answer::get(from)?),
            3 => Ask::Keep(usize::get(from)?, bool::get(from)?),
            4 => Ask::Restore(slice(from)?),
            5 => Ask::State,
            6 => Ask::Look(Look::get(from)?),
            7 => Ask::Insert { drive: usize::get(from)?, disk: Answer::get(from)? },
            8 => Ask::Changes { system: system(from)?, state: slice(from)? },
            9 => {
                let (input, later, [rate, time, back, ahead]) = (Input::get(from)?, many(from, Input::get)?, Answer::get(from)?);
                let ([drive_sound, side], [fast, marks, weave]) = (Answer::get(from)?, Answer::get(from)?);
                Ask::Run(Run { input, later, rate, drive_sound, side, told: Answer::get(from)?, time, fast, marks, back, ahead, weave })
            }
            _ => return None,
        })
    }
}

impl<'a> Start<'a> {
    fn put(&self, out: &mut Vec<u8>) {
        let Self { system, name, disks, first, options, roms, state, changes, words } = self;
        put_slice(system.about().name.as_bytes(), out);
        put_slice(name.as_bytes(), out);
        disks.len().put(out);
        disks.iter().for_each(|d| put_slice(d, out));
        first.put(out);
        options.len().put(out);
        options.iter().for_each(|o| o.put(out));
        // By their place in our own lists.
        let known = || roms.iter().filter_map(|(rom, data)| Some((all_roms().position(|r| r == *rom)?, data)));
        known().count().put(out);
        known().for_each(|(place, data)| {
            place.put(out);
            put_slice(data, out);
        });
        put_maybe(*state, out);
        put_maybe(*changes, out);
        // An app from before there were any knows nothing of them: it never gets some.
        if !words.is_empty() {
            put_slice(words.as_bytes(), out);
        }
    }

    fn get(from: &mut Bytes<'a>) -> Option<Self> {
        let (system, name) = (system(from)?, text(from)?);
        let disks = (0..usize::get(from)?).map(|_| slice(from)).collect::<Option<_>>()?;
        let (first, options) = (usize::get(from)?, many(from, usize::get)?);
        let roms = (0..usize::get(from)?).map(|_| Some((all_roms().nth(usize::get(from)?)?, slice(from)?))).collect::<Option<_>>()?;
        Some(Self { system, name, disks, first, options, roms, state: maybe(from)?, changes: maybe(from)?, words: if from.is_empty() { "" } else { text(from)? } })
    }
}
