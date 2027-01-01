//! What a guest answers, as bytes: its memory is its own, so the kernel takes nothing in it for a value of a type of ours. `put` is the guest's
//! part, `get` the kernel's: that one copies, believes no number, and says `None` to everything that `put` can't have written.

use alloc::{string::String, vec::Vec};
use core::task::Poll;

use crate::{Entry, Error, Fault, Kind, MOST, MOST_FROM, PIECE, Sample, Video, Wish};

/// Drives of a machine, and options of an app, at most.
pub const DRIVES: usize = 4;
pub const OPTIONS: usize = 8;

/// Bytes of a name, a path or a reason.
pub const MOST_TEXT: usize = 4 << 10;
/// Of the name of a thing in a folder: a file on the card can't have more either. Whoever lists a folder has a lot of them.
pub const MOST_NAME: usize = 255;
/// Things in a folder of a guest, and ROMs that are missing.
pub const MOST_ENTRIES: usize = 4096;
/// Samples for one answer: a fifth of a second. More than a picture has, also a slow one.
pub const MOST_SOUND: usize = 48_000 / 5;
/// Bytes of a state before it is packed: that of a Macintosh has 32 MB of memory and what is around it.
pub const MOST_STATE: usize = 40 << 20;
/// Pixels: more than that no display shows.
pub const LARGEST_PICTURE: (usize, usize) = (768, 576);
/// No file is that long.
const LONGEST_FILE: u64 = 1 << 40;

/// Bytes that a guest has left. Each is read once.
pub struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    pub fn new(all: &'a [u8]) -> Self {
        Self(all)
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        self.0.split_off(..n)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn byte(&mut self) -> Option<u8> {
        self.array().map(|[b]| b)
    }

    pub fn len(&mut self, most: usize) -> Option<usize> {
        usize::get(self).filter(|n| *n <= most)
    }

    /// So many at most, as they lie there.
    pub fn slice(&mut self, most: usize) -> Option<&'a [u8]> {
        let n = self.len(most)?;
        self.take(n)
    }

    /// All of it, and nothing more.
    pub fn whole<T: Answer>(mut self) -> Option<T> {
        T::get(&mut self).filter(|_| self.0.is_empty())
    }
}

pub trait Answer: Sized {
    fn put(&self, out: &mut Vec<u8>);
    fn get(from: &mut Bytes) -> Option<Self>;
}

pub fn put_slice(slice: &[u8], out: &mut Vec<u8>) {
    slice.len().put(out);
    out.extend_from_slice(slice);
}

macro_rules! numbers {
    ($($t:ty as $wide:ty)*) => { $(impl Answer for $t {
        fn put(&self, out: &mut Vec<u8>) {
            out.extend((*self as $wide).to_le_bytes());
        }

        fn get(from: &mut Bytes) -> Option<Self> {
            <$t>::try_from(<$wide>::from_le_bytes(from.array()?)).ok()
        }
    })* };
}
numbers!(u32 as u32 u64 as u64 usize as u64);

impl Answer for () {
    fn put(&self, _: &mut Vec<u8>) {}

    fn get(_: &mut Bytes) -> Option<Self> {
        Some(())
    }
}

impl Answer for bool {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(*self as u8);
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        from.byte().map(|b| b != 0)
    }
}

impl Answer for String {
    /// The beginning, if it is too long.
    fn put(&self, out: &mut Vec<u8>) {
        put_slice(&self.as_bytes()[..self.floor_char_boundary(MOST_TEXT)], out);
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        from.slice(MOST_TEXT).map(|text| String::from_utf8_lossy(text).into_owned())
    }
}

impl Answer for Vec<u8> {
    fn put(&self, out: &mut Vec<u8>) {
        put_slice(self, out);
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        from.slice(MOST_STATE).map(<[u8]>::to_vec)
    }
}

impl Answer for Vec<Entry> {
    fn put(&self, out: &mut Vec<u8>) {
        let some = &self[..self.len().min(MOST_ENTRIES)];
        some.len().put(out);
        some.iter().for_each(|e| e.put(out));
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        // Grows with what is really there.
        let n = from.len(MOST_ENTRIES)?;
        (0..n).map(|_| Entry::get(from)).collect()
    }
}

impl<T: Answer> Answer for Option<T> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_some().put(out);
        self.iter().for_each(|value| value.put(out));
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        if bool::get(from)? { T::get(from).map(Some) } else { Some(None) }
    }
}

impl<T: Answer, E: Answer> Answer for Result<T, E> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_ok().put(out);
        match self {
            Ok(value) => value.put(out),
            Err(why) => why.put(out),
        }
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        if bool::get(from)? { T::get(from).map(Ok) } else { E::get(from).map(Err) }
    }
}

impl<T: Answer> Answer for Poll<T> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_ready().put(out);
        if let Poll::Ready(value) = self {
            value.put(out);
        }
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        if bool::get(from)? { T::get(from).map(Poll::Ready) } else { Some(Poll::Pending) }
    }
}

impl<A: Answer, B: Answer> Answer for (A, B) {
    fn put(&self, out: &mut Vec<u8>) {
        self.0.put(out);
        self.1.put(out);
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        Some((A::get(from)?, B::get(from)?))
    }
}

impl<T: Answer + Copy + Default, const N: usize> Answer for [T; N] {
    fn put(&self, out: &mut Vec<u8>) {
        self.iter().for_each(|value| value.put(out));
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        let mut all = [T::default(); N];
        for value in &mut all {
            *value = T::get(from)?;
        }
        Some(all)
    }
}

const KINDS: [Kind; 5] = [Kind::Folder, Kind::File, Kind::Game, Kind::State, Kind::Value];

impl Answer for Kind {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(match self {
            Kind::Folder => 0,
            Kind::File => 1,
            Kind::Game => 2,
            Kind::State => 3,
            Kind::Value => 4,
        });
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        KINDS.get(from.byte()? as usize).copied()
    }
}

/// Without a picture: machines have none, and it would be shared.
impl Answer for Entry {
    fn put(&self, out: &mut Vec<u8>) {
        self.kind.put(out);
        put_slice(&self.name.as_bytes()[..self.name.floor_char_boundary(MOST_NAME)], out);
        self.size.put(out);
        self.time.put(out);
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        Some(Self { kind: Kind::get(from)?, name: String::from_utf8_lossy(from.slice(MOST_NAME)?).into_owned(), size: u64::get(from)?, time: u64::get(from)? })
    }
}

impl Answer for Fault {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(match self {
            Fault::NotFound => 0,
            Fault::NotAFolder => 1,
            Fault::IsAFolder => 2,
            Fault::Exists => 3,
            Fault::NotEmpty => 4,
            Fault::ReadOnly => 5,
            Fault::Full => 6,
            Fault::NoCard => 7,
            Fault::BadName => 8,
            Fault::NoGuest => 9,
            Fault::Other(_) => 10,
            Fault::Certificate(_) => 11,
            Fault::Secure(_) => 12,
        });
        if let Fault::Other(why) | Fault::Certificate(why) | Fault::Secure(why) = self {
            why.put(out);
        }
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        Some(match from.byte()? {
            0 => Fault::NotFound,
            1 => Fault::NotAFolder,
            2 => Fault::IsAFolder,
            3 => Fault::Exists,
            4 => Fault::NotEmpty,
            5 => Fault::ReadOnly,
            6 => Fault::Full,
            7 => Fault::NoCard,
            8 => Fault::BadName,
            9 => Fault::NoGuest,
            10 => Fault::Other(String::get(from)?),
            11 => Fault::Certificate(String::get(from)?),
            12 => Fault::Secure(String::get(from)?),
            _ => return None,
        })
    }
}

impl Answer for Error {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Error::Ending => out.push(0),
            Error::Roms(roms) => {
                out.push(1);
                roms.len().put(out);
                roms.iter().for_each(|i| i.put(out));
            }
            Error::Game(why) => {
                out.push(2);
                why.put(out);
            }
            Error::Changes => out.push(3),
            Error::State => out.push(4),
            Error::OlderState => out.push(5),
            Error::NewerState => out.push(6),
        }
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        Some(match from.byte()? {
            0 => Error::Ending,
            1 => {
                // More than any list has.
                let n = from.len(256)?;
                Error::Roms((0..n).map(|_| usize::get(from)).collect::<Option<_>>()?)
            }
            2 => Error::Game(String::get(from)?),
            3 => Error::Changes,
            4 => Error::State,
            5 => Error::OlderState,
            6 => Error::NewerState,
            _ => return None,
        })
    }
}

impl Answer for Wish {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Wish::Names => out.push(0),
            Wish::Read { file, from, len } => {
                out.push(1);
                file.put(out);
                from.put(out);
                len.put(out);
            }
            Wish::Write { file, from, data } => {
                out.push(2);
                file.put(out);
                from.put(out);
                data.put(out);
            }
            Wish::Journal => out.push(3),
            Wish::Time => out.push(4),
            Wish::Notes => out.push(5),
            Wish::Note(text) => {
                out.push(6);
                put_slice(&text.as_bytes()[..text.floor_char_boundary(PIECE)], out);
            }
            Wish::Call { host, port } => {
                out.push(7);
                put_slice(&host.as_bytes()[..host.floor_char_boundary(MOST_NAME)], out);
                (*port as u32).put(out);
            }
            Wish::Say { call, data } => {
                out.push(8);
                call.put(out);
                put_slice(&data[..data.len().min(PIECE)], out);
            }
            Wish::Take { call, len } => {
                out.push(9);
                call.put(out);
                (*len).min(PIECE).put(out);
            }
            Wish::HangUp(call) => {
                out.push(10);
                call.put(out);
            }
            Wish::List(path) => {
                out.push(16);
                path.put(out);
            }
            Wish::Save { file, data } => {
                out.push(17);
                file.put(out);
                data.put(out);
            }
            Wish::Append { file, data } => {
                out.push(18);
                file.put(out);
                data.put(out);
            }
            Wish::Remove(path) => {
                out.push(19);
                path.put(out);
            }
            Wish::Secure { host, port } => {
                out.push(11);
                put_slice(&host.as_bytes()[..host.floor_char_boundary(MOST_NAME)], out);
                (*port as u32).put(out);
            }
            Wish::Noise => out.push(12),
            Wish::Dial(number) => {
                out.push(13);
                put_slice(&number.as_bytes()[..number.floor_char_boundary(MOST_NAME)], out);
            }
            Wish::Layout => out.push(20),
            Wish::Words => out.push(21),
            Wish::Give { file, from } => {
                out.push(22);
                file.put(out);
                from.chars().take(MOST_FROM).collect::<String>().put(out);
            }
            Wish::Knows => out.push(23),
            Wish::Colours => out.push(24),
        }
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        let place = |from: &mut Bytes| u64::get(from).filter(|at| *at < LONGEST_FILE);
        Some(match from.byte()? {
            0 => Wish::Names,
            1 => Wish::Read { file: String::get(from)?, from: place(from)?, len: from.len(MOST)? },
            2 => Wish::Write { file: String::get(from)?, from: place(from)?, data: from.slice(MOST)?.to_vec() },
            3 => Wish::Journal,
            4 => Wish::Time,
            5 => Wish::Notes,
            6 => Wish::Note(String::from_utf8_lossy(from.slice(PIECE)?).into_owned()),
            7 => Wish::Call { host: String::from_utf8_lossy(from.slice(MOST_NAME)?).into_owned(), port: u32::get(from)?.try_into().ok()? },
            8 => Wish::Say { call: u32::get(from)?, data: from.slice(PIECE)?.to_vec() },
            9 => Wish::Take { call: u32::get(from)?, len: from.len(PIECE)? },
            10 => Wish::HangUp(u32::get(from)?),
            16 => Wish::List(String::get(from)?),
            17 => Wish::Save { file: String::get(from)?, data: from.slice(MOST)?.to_vec() },
            18 => Wish::Append { file: String::get(from)?, data: from.slice(MOST)?.to_vec() },
            19 => Wish::Remove(String::get(from)?),
            11 => Wish::Secure { host: String::from_utf8_lossy(from.slice(MOST_NAME)?).into_owned(), port: u32::get(from)?.try_into().ok()? },
            12 => Wish::Noise,
            13 => Wish::Dial(String::from_utf8_lossy(from.slice(MOST_NAME)?).into_owned()),
            20 => Wish::Layout,
            21 => Wish::Words,
            22 => Wish::Give { file: String::get(from)?, from: String::from_utf8_lossy(from.slice(4 * MOST_FROM)?).into_owned() },
            23 => Wish::Knows,
            24 => Wish::Colours,
            _ => return None,
        })
    }
}

/// One that a display can show: whoever has it divides by all of these.
impl Answer for Video {
    fn put(&self, out: &mut Vec<u8>) {
        [self.width, self.height].put(out);
        [self.clock, self.ticks].put(out);
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        let ([width, height], [clock, ticks]) = (<[usize; 2]>::get(from)?, <[u32; 2]>::get(from)?);
        let good = (1..=LARGEST_PICTURE.0).contains(&width) && (1..=LARGEST_PICTURE.1).contains(&height) && clock > 0 && ticks > 0;
        good.then_some(Self { width, height, clock, ticks })
    }
}

/// How a machine is after a piece of work, so that nobody needs to ask it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub starting: bool,
    /// It says that it can't go on.
    pub failed: Option<String>,
    /// How many drives there are, and the disk in each.
    pub drives: usize,
    pub inside: [Option<usize>; DRIVES],
    pub has_disk: bool,
    /// The mode it wants, by its name.
    pub screen: Option<String>,
    /// It has ended itself.
    pub over: bool,
    /// It was told to start again, and doesn't.
    pub stuck: bool,
    /// The file it is at.
    pub file: Option<String>,
    /// Its options that can be set within.
    pub options: [Option<usize>; OPTIONS],
}

impl Answer for Facts {
    fn put(&self, out: &mut Vec<u8>) {
        [self.starting, self.has_disk].put(out);
        // Together, as there are apps that only know the first of them.
        out.push(self.over as u8 | (self.stuck as u8) << 1);
        self.failed.put(out);
        self.file.put(out);
        self.drives.put(out);
        self.inside.put(out);
        self.options.put(out);
        self.screen.put(out);
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        let [starting, has_disk] = Answer::get(from)?;
        let ends = from.byte()?;
        let (over, stuck) = (ends & 1 != 0, ends & 2 != 0);
        let (failed, file) = Answer::get(from)?;
        let drives = from.len(DRIVES)?;
        let (inside, options) = Answer::get(from)?;
        let screen = Answer::get(from)?;
        Some(Self { starting, failed, drives, inside, has_disk, screen, over, stuck, file, options })
    }
}

/// What a piece of work with a machine has come to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// True: a new machine goes on from a state.
    pub done: Result<bool, Error>,
    pub video: Option<Video>,
    /// Pictures computed.
    pub count: u32,
    pub sound: Vec<Sample>,
    pub wish: Option<Wish>,
    /// It was asked, and wants nothing of the card.
    pub content: bool,
    pub facts: Facts,
    /// Bytes of memory that it has.
    pub used: usize,
}

impl Answer for Report {
    /// Sound beyond the limit is left out.
    fn put(&self, out: &mut Vec<u8>) {
        self.done.put(out);
        self.video.put(out);
        self.count.put(out);
        self.content.put(out);
        self.wish.put(out);
        self.facts.put(out);
        self.used.put(out);
        let sound = &self.sound[..self.sound.len().min(MOST_SOUND)];
        sound.len().put(out);
        out.extend(sound.iter().flat_map(|[l, r]| (*l as u16 as u32 | (*r as u16 as u32) << 16).to_le_bytes()));
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        let (done, video) = Answer::get(from)?;
        let (count, content) = Answer::get(from)?;
        let (wish, facts) = Answer::get(from)?;
        let used = usize::get(from)?;
        let samples = from.len(MOST_SOUND)?;
        let sound = from.take(4 * samples)?.as_chunks().0.iter().map(|[a, b, c, d]| [i16::from_le_bytes([*a, *b]), i16::from_le_bytes([*c, *d])]).collect();
        Some(Self { done, video, count, sound, wish, content, facts, used })
    }
}
