//! What a guest is asked, as bytes: the kernel writes them to the tray, and the guest can only read there. A guest that was made elsewhere, as a
//! file, understands them just as one that is built in. What comes back is in `answer.rs`.
//!
//! Large parts are never copied to be understood: a disk may be half as large as all that a guest has.

use alloc::{string::String, vec::Vec};

use crate::answer::{Answer, Bytes, put_slice};
use crate::{Calling, Field, Input, Keys, Mouse, Pad, Told};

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
    Changes { system: &'a str, state: &'a [u8] },
    /// Like `Picture`: more than one picture, or one of before. Behind the report comes a `Ran`.
    Run(Run),
}

/// Pictures in another way than one after the other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    pub input: Input,
    /// For the pictures after the first; the last one holds for all that follow.
    pub later: Vec<Input>,
    pub rate: u32,
    pub drive_sound: usize,
    pub side: usize,
    pub told: Option<Told>,
    /// Microseconds for all of it.
    pub time: u32,
    /// As many pictures as there is time for; only the last one is drawn.
    pub fast: bool,
    /// Marks are made to go back to.
    pub marks: bool,
    /// Not 0: first goes back by so many pictures.
    pub back: u32,
    /// Of a machine that makes fields of a picture whole ones are wanted, with twice the lines.
    pub weave: bool,
    /// Shows the picture that will be so many pictures later if nothing changes. What is heard, and all that stays, is of the one that it is about. Only if
    /// it is neither `fast` nor goes `back`, and if there is time.
    pub ahead: u32,
}

/// What can be said about going back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ran {
    pub can: CanGoBack,
    /// How many pictures before the last mark there are, in how many marks, and the bytes they take.
    pub pictures: u32,
    pub marks: u32,
    pub bytes: u32,
    /// Pictures that it went back this time.
    pub back: u32,
    /// Microseconds that the last mark took, and the last way back.
    pub mark_us: u32,
    pub back_us: u32,
    /// The same for a picture that nobody hears or sees, and for one that is heard and shown.
    pub quiet_us: u32,
    pub loud_us: u32,
    /// Which lines the last picture has, if it is only a field.
    pub field: Option<Field>,
    /// By how many pictures the one that was drawn last is ahead, and the microseconds for that, with the mark and the way back.
    pub ahead: u32,
    pub ahead_us: u32,
    /// It should have been, and there was no time.
    pub is_short: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CanGoBack {
    /// Nobody asked for marks yet.
    #[default]
    Unknown,
    Yes,
    /// Not this machine, or not with what it has in its drives.
    Never,
    /// Too little of its memory is left.
    NoRoom,
}

/// All that a machine starts with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start<'a> {
    /// The name of the app.
    pub system: &'a str,
    /// Of the file it is started with. Empty: without one.
    pub name: &'a str,
    /// In their order, and which one it starts with.
    pub disks: Vec<&'a [u8]>,
    pub first: usize,
    pub options: Vec<usize>,
    /// ROMs by their place in Flyback's own list: for its emulators.
    pub roms: Vec<(usize, &'a [u8])>,
    /// A state to go on from.
    pub state: Option<&'a [u8]>,
    /// What the game wrote to its disk.
    pub changes: Option<&'a [u8]>,
    /// What somebody has typed behind its name, or a link. Only for an app that says it takes them.
    pub words: &'a str,
}

impl<'a> Start<'a> {
    /// What is in the file it is started with. Empty: there is none, or it is read in pieces.
    pub fn data(&self) -> &'a [u8] {
        self.disks.get(self.first).copied().unwrap_or_default()
    }
}

/// Something in a machine, by its path there: the functions of `Inside`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look<'a> {
    /// `Vec<Entry>`
    List(&'a str),
    /// `Entry`
    Entry(&'a str),
    /// `Vec<u8>`
    Read { path: &'a str, from: u64, len: usize },
    /// `()`, like the next two.
    Write { path: &'a str, from: u64, data: &'a [u8] },
    Remove(&'a str),
    Rename { from: &'a str, to: &'a str },
    /// `(u64, u64)`
    Room(&'a str),
}

/// Most bytes that somebody reads at once.
pub const MOST_READ: usize = 1 << 20;

pub fn text<'a>(from: &mut Bytes<'a>) -> Option<&'a str> {
    core::str::from_utf8(slice(from)?).ok()
}

/// From the kernel, so there is no limit but what is there.
pub fn slice<'a>(from: &mut Bytes<'a>) -> Option<&'a [u8]> {
    from.slice(usize::MAX)
}

pub fn maybe<'a>(from: &mut Bytes<'a>) -> Option<Option<&'a [u8]>> {
    if bool::get(from)? { slice(from).map(Some) } else { Some(None) }
}

pub fn put_maybe(slice: Option<&[u8]>, out: &mut Vec<u8>) {
    slice.is_some().put(out);
    slice.iter().for_each(|s| put_slice(s, out));
}

/// So many of them. The memory for it grows with what is really there.
pub fn many<T>(from: &mut Bytes, get: impl Fn(&mut Bytes) -> Option<T>) -> Option<Vec<T>> {
    (0..usize::get(from)?).map(|_| get(from)).collect()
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
                put_slice(system.as_bytes(), out);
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
            8 => Ask::Changes { system: text(from)?, state: slice(from)? },
            9 => {
                let (input, later, [rate, time, back, ahead]) = (Input::get(from)?, many(from, Input::get)?, Answer::get(from)?);
                let ([drive_sound, side], [fast, marks, weave]) = (Answer::get(from)?, Answer::get(from)?);
                Ask::Run(Run { input, later, rate, drive_sound, side, told: Answer::get(from)?, time, fast, marks, back, ahead, weave })
            }
            _ => return None,
        })
    }
}

impl Answer for Ran {
    fn put(&self, out: &mut Vec<u8>) {
        let Self { can, pictures, marks, bytes, back, mark_us, back_us, quiet_us, loud_us, ahead, ahead_us, is_short, field } = *self;
        [can as u32, pictures, marks, bytes, back, mark_us, back_us, quiet_us, loud_us, ahead, ahead_us, is_short as u32, field.map_or(0, |f| 1 + f as u32)].put(out);
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        let [can, pictures, marks, bytes, back, mark_us, back_us, quiet_us, loud_us, ahead, ahead_us, is_short, field] = Answer::get(from)?;
        let can = [CanGoBack::Unknown, CanGoBack::Yes, CanGoBack::Never, CanGoBack::NoRoom].into_iter().nth(can as usize)?;
        let field = [None, Some(Field::Upper), Some(Field::Lower)].into_iter().nth(field as usize)?;
        Some(Self { can, pictures, marks, bytes, back, mark_us, back_us, quiet_us, loud_us, ahead, ahead_us, is_short: is_short != 0, field })
    }
}

impl<'a> Start<'a> {
    fn put(&self, out: &mut Vec<u8>) {
        let Self { system, name, disks, first, options, roms, state, changes, words } = self;
        put_slice(system.as_bytes(), out);
        put_slice(name.as_bytes(), out);
        disks.len().put(out);
        disks.iter().for_each(|d| put_slice(d, out));
        first.put(out);
        options.len().put(out);
        options.iter().for_each(|o| o.put(out));
        roms.len().put(out);
        roms.iter().for_each(|(place, data)| {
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
        let (system, name) = (text(from)?, text(from)?);
        let disks = (0..usize::get(from)?).map(|_| slice(from)).collect::<Option<_>>()?;
        let (first, options) = (usize::get(from)?, many(from, usize::get)?);
        let roms = (0..usize::get(from)?).map(|_| Some((usize::get(from)?, slice(from)?))).collect::<Option<_>>()?;
        Some(Self { system, name, disks, first, options, roms, state: maybe(from)?, changes: maybe(from)?, words: if from.is_empty() { "" } else { text(from)? } })
    }
}

impl<'a> Look<'a> {
    pub fn put(&self, out: &mut Vec<u8>) {
        let mut path = |kind: u8, path: &str| {
            out.push(kind);
            put_slice(path.as_bytes(), out);
        };
        match self {
            Look::List(p) => path(0, p),
            Look::Entry(p) => path(1, p),
            Look::Read { path: p, from, len } => {
                path(2, p);
                from.put(out);
                len.put(out);
            }
            Look::Write { path: p, from, data } => {
                path(3, p);
                from.put(out);
                put_slice(data, out);
            }
            Look::Remove(p) => path(4, p),
            Look::Rename { from, to } => {
                path(5, from);
                put_slice(to.as_bytes(), out);
            }
            Look::Room(p) => path(6, p),
        }
    }

    pub fn get(from: &mut Bytes<'a>) -> Option<Self> {
        let (kind, path) = (from.byte()?, text(from)?);
        Some(match kind {
            0 => Look::List(path),
            1 => Look::Entry(path),
            2 => Look::Read { path, from: u64::get(from)?, len: usize::get(from).filter(|n| *n <= MOST_READ)? },
            3 => Look::Write { path, from: u64::get(from)?, data: slice(from)? },
            4 => Look::Remove(path),
            5 => Look::Rename { from: path, to: text(from)? },
            6 => Look::Room(path),
            _ => return None,
        })
    }
}

/// Among the buttons of the first pad, where no button is: how far the sticks are pushed comes behind the keys.
const STICKS: u16 = 1 << 15;

impl Answer for Input {
    fn put(&self, out: &mut Vec<u8>) {
        let Self { pads: [Pad(a), Pad(b)], keys, mouse: Mouse { x, y, wheel, left, right, middle }, sticks } = *self;
        // An app from before there were sticks knows nothing of them: it never gets one.
        let has_sticks = sticks != [[0; 2]; 2];
        let a = a & !STICKS | if has_sticks { STICKS } else { 0 };
        [a as u32 | (b as u32) << 16, x as u16 as u32 | (y as u16 as u32) << 16, wheel as u16 as u32].put(out);
        [left, right, middle].put(out);
        keys.words().put(out);
        if has_sticks {
            let [[a, b], [c, d]] = sticks;
            u32::from_le_bytes([a, b, c, d].map(|v| v as u8)).put(out);
        }
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        let ([pads, way, wheel], [left, right, middle]) = (<[u32; 3]>::get(from)?, <[bool; 3]>::get(from)?);
        let mouse = Mouse { x: way as u16 as i16, y: (way >> 16) as u16 as i16, wheel: wheel as u16 as i16, left, right, middle };
        let keys = Keys::of_words(Answer::get(from)?);
        let [a, b, c, d] = if pads as u16 & STICKS != 0 { u32::get(from)?.to_le_bytes().map(|v| v as i8) } else { [0; 4] };
        Some(Self { pads: [Pad(pads as u16 & !STICKS), Pad((pads >> 16) as u16)], keys, mouse, sticks: [[a, b], [c, d]] })
    }
}

/// Whole, unlike what a guest says: it comes from the kernel.
fn put_text(text: &str, out: &mut Vec<u8>) {
    put_slice(text.as_bytes(), out);
}

fn own_text(from: &mut Bytes) -> Option<String> {
    text(from).map(String::from)
}

impl Answer for Told {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Told::Names(names) => {
                out.push(0);
                names.len().put(out);
                names.iter().for_each(|(name, size)| {
                    put_text(name, out);
                    size.put(out);
                });
            }
            Told::Read(data) => {
                out.push(1);
                put_slice(data, out);
            }
            Told::Written => out.push(2),
            Told::Journal { size, whose, seed, note } => {
                out.push(3);
                [*size, *whose, *seed].put(out);
                put_text(note, out);
            }
            Told::Time { now, zone } => {
                out.push(4);
                now.put(out);
                (*zone as u32).put(out);
            }
            Told::Notes(text) => {
                out.push(5);
                put_text(text, out);
            }
            Told::Call(call) => {
                out.push(6);
                call.put(out);
            }
            Told::Said(n) => {
                out.push(7);
                n.put(out);
            }
            Told::Taken(data, how) => {
                out.push(8);
                put_slice(data, out);
                how.put(out);
            }
            Told::HungUp => out.push(9),
            Told::Noise(noise) => {
                out.push(11);
                out.extend(noise);
            }
            Told::Layout(layout) => out.extend([12, *layout as u8]),
            Told::Words(words) => {
                out.push(13);
                put_text(words, out);
            }
            Told::Given { path, started } => {
                out.push(14);
                put_text(path, out);
                started.put(out);
            }
            Told::Colours { back, text, dim, link, accent } => {
                out.push(16);
                [*back, *text, *dim, *link, *accent].put(out);
            }
            Told::Knows(endings) => {
                out.push(15);
                endings.len().put(out);
                endings.iter().for_each(|e| put_text(e, out));
            }
            Told::Failed(why) => {
                out.push(10);
                put_text(why, out);
            }
        }
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        Some(match from.byte()? {
            0 => Told::Names(many(from, |from| Some((own_text(from)?, u64::get(from)?)))?),
            1 => Told::Read(slice(from)?.to_vec()),
            2 => Told::Written,
            3 => {
                let [size, whose, seed] = Answer::get(from)?;
                Told::Journal { size, whose, seed, note: own_text(from)? }
            }
            4 => Told::Time { now: u64::get(from)?, zone: u32::get(from)? as i32 },
            5 => Told::Notes(own_text(from)?),
            6 => Told::Call(u32::get(from)?),
            7 => Told::Said(usize::get(from)?),
            8 => Told::Taken(slice(from)?.to_vec(), Calling::get(from)?),
            9 => Told::HungUp,
            10 => Told::Failed(own_text(from)?),
            11 => {
                let mut noise = [0; crate::NOISE];
                for byte in &mut noise {
                    *byte = from.byte()?;
                }
                Told::Noise(noise)
            }
            12 => Told::Layout(if from.byte()? == crate::Layout::Us as u8 { crate::Layout::Us } else { crate::Layout::German }),
            13 => Told::Words(own_text(from)?),
            14 => Told::Given { path: own_text(from)?, started: bool::get(from)? },
            15 => Told::Knows(many(from, own_text)?),
            16 => {
                let [back, text, dim, link, accent] = Answer::get(from)?;
                Told::Colours { back, text, dim, link, accent }
            }
            _ => return None,
        })
    }
}

impl Answer for Calling {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(match self {
            Calling::Asks => 0,
            Calling::Opening => 1,
            Calling::Open => 2,
            Calling::Ended => 3,
            Calling::Failed(_) => 4,
        });
        if let Calling::Failed(why) = self {
            put_text(why, out);
        }
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        Some(match from.byte()? {
            0 => Calling::Asks,
            1 => Calling::Opening,
            2 => Calling::Open,
            3 => Calling::Ended,
            4 => Calling::Failed(own_text(from)?),
            _ => return None,
        })
    }
}
