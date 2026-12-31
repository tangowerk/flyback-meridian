//! What a tool has open. Small files are kept here from the moment it writes to one until it closes it, and then stored as a whole: so it may write into
//! the middle of them, and a file on the card is always all of the old one or all of the new one.

use crate::{Entry, errno};
use alloc::{string::String, vec::Vec};

/// Numbers that it can have.
const MOST: usize = 256;
/// Bytes of a file that is kept here, and of all of them. Larger ones can only be read, or written from the beginning to the end.
pub const MOST_KEPT: usize = 4 << 20;
const MOST_ALL: usize = 12 << 20;
/// Of them pieces of files that are only read.
const MOST_READ: usize = 2 << 20;
/// Names in open folders, beside those in the one that is listed last.
const MOST_LISTED: usize = 20_000;
/// Read and written at once.
pub const PIECE: usize = 64 << 10;

pub enum Kind {
    In,
    Out,
    Errors,
    /// Whoever sits there, wherever input and output lead.
    Person,
    Null,
    Zero,
    Noise,
    /// One of `images`.
    File(usize),
    Folder { path: String, entries: Option<Vec<Entry>> },
    /// To another computer.
    Line(u32),
}

pub struct Open {
    pub kind: Kind,
    refs: usize,
    pub at: u64,
    pub reads: bool,
    pub writes: bool,
    pub appends: bool,
    /// It doesn't want to wait.
    pub hasty: bool,
}

pub enum Data {
    /// On the card, but for the piece from `from` on that was read last.
    Far { size: u64, from: u64, piece: Vec<u8> },
    Whole { data: Vec<u8>, changed: bool },
    /// Too large to be kept: so much of it was stored, and the next bytes wait.
    Flows { at: u64, behind: bool, rest: Vec<u8> },
}

/// A file that is open, once or several times.
pub struct Image {
    pub path: String,
    pub time: u64,
    pub data: Data,
    refs: usize,
    /// Nobody will find it any more: it isn't stored.
    pub gone: bool,
}

impl Image {
    pub fn size(&self) -> u64 {
        match &self.data {
            Data::Far { size, .. } => *size,
            Data::Whole { data, .. } => data.len() as u64,
            Data::Flows { at, rest, .. } => at + rest.len() as u64,
        }
    }

    pub fn is_unsaved(&self) -> bool {
        !self.gone && !matches!(self.data, Data::Far { .. } | Data::Whole { changed: false, .. })
    }
}

#[derive(Default)]
pub struct Files {
    numbers: Vec<Option<usize>>,
    opens: Vec<Option<Open>>,
    images: Vec<Option<Image>>,
}

fn put<T>(all: &mut Vec<Option<T>>, value: T) -> usize {
    match all.iter().position(Option::is_none) {
        Some(i) => {
            all[i] = Some(value);
            i
        }
        None => {
            all.push(Some(value));
            all.len() - 1
        }
    }
}

impl Open {
    pub fn new(kind: Kind, reads: bool, writes: bool) -> Self {
        Self { kind, refs: 0, at: 0, reads, writes, appends: false, hasty: false }
    }
}

impl Files {
    pub fn new() -> Self {
        let mut files = Self::default();
        for (kind, reads) in [(Kind::In, true), (Kind::Out, false), (Kind::Errors, false)] {
            let _ = files.add(Open::new(kind, reads, !reads), 0);
        }
        files
    }

    /// Its number, the first one from `least` on that is free.
    pub fn add(&mut self, open: Open, least: usize) -> Result<usize, i32> {
        if let Kind::File(image) = open.kind
            && let Some(Some(image)) = self.images.get_mut(image)
        {
            image.refs += 1;
        }
        let place = put(&mut self.opens, open);
        let done = self.number(place, least);
        if done.is_err() {
            self.forget(place);
        }
        done
    }

    fn number(&mut self, place: usize, least: usize) -> Result<usize, i32> {
        let n = (least..MOST).find(|n| self.numbers.get(*n).is_none_or(Option::is_none)).ok_or(errno::MFILE)?;
        self.set(n, place);
        Ok(n)
    }

    fn set(&mut self, n: usize, place: usize) {
        if self.numbers.len() <= n {
            self.numbers.resize(n + 1, None);
        }
        self.numbers[n] = Some(place);
        if let Some(Some(open)) = self.opens.get_mut(place) {
            open.refs += 1;
        }
    }

    fn place(&self, n: u64) -> Result<usize, i32> {
        usize::try_from(n).ok().and_then(|n| *self.numbers.get(n)?).ok_or(errno::BADF)
    }

    /// Another number for the same: the first free one, or `exactly` this one, which must not be in use.
    pub fn again(&mut self, n: u64, least: u64, exactly: bool) -> Result<usize, i32> {
        let (place, least) = (self.place(n)?, usize::try_from(least).ok().filter(|n| *n < MOST).ok_or(if exactly { errno::BADF } else { errno::INVAL })?);
        if exactly {
            self.set(least, place);
            return Ok(least);
        }
        self.number(place, least)
    }

    pub fn is_open(&self, n: u64) -> bool {
        self.place(n).is_ok()
    }

    pub fn open(&mut self, n: u64) -> Result<&mut Open, i32> {
        let place = self.place(n)?;
        self.opens[place].as_mut().ok_or(errno::BADF)
    }

    pub fn image(&mut self, i: usize) -> Result<&mut Image, i32> {
        self.images.get_mut(i).and_then(Option::as_mut).ok_or(errno::BADF)
    }

    /// The one with this path that is open. On the card large and small letters are the same.
    pub fn find(&self, path: &str) -> Option<usize> {
        self.images.iter().position(|i| i.as_ref().is_some_and(|i| !i.gone && i.path.eq_ignore_ascii_case(path)))
    }

    /// Nobody has it open yet: `add` must follow, or `drop_image`.
    pub fn add_image(&mut self, path: String, time: u64, data: Data) -> usize {
        put(&mut self.images, Image { path, time, data, refs: 0, gone: false })
    }

    pub fn drop_image(&mut self, i: usize) {
        if self.images.get(i).is_some_and(|image| image.as_ref().is_some_and(|i| i.refs == 0)) {
            self.images[i] = None;
        }
    }

    /// The file that nobody has any more once this number is closed, and that has to be stored before.
    pub fn last_of(&self, n: u64) -> Result<Option<usize>, i32> {
        let open = self.opens[self.place(n)?].as_ref().ok_or(errno::BADF)?;
        let Kind::File(i) = open.kind else { return Ok(None) };
        let is_last = open.refs == 1 && self.images[i].as_ref().is_some_and(|image| image.refs == 1 && image.is_unsaved());
        Ok(is_last.then_some(i))
    }

    /// The line that nobody has any more once this number is closed.
    pub fn last_line(&self, n: u64) -> Result<Option<u32>, i32> {
        let open = self.opens[self.place(n)?].as_ref().ok_or(errno::BADF)?;
        Ok(match open.kind {
            Kind::Line(id) if open.refs == 1 => Some(id),
            _ => None,
        })
    }

    pub fn unsaved(&self) -> Option<usize> {
        self.images.iter().position(|i| i.as_ref().is_some_and(Image::is_unsaved))
    }

    pub fn close(&mut self, n: u64) -> Result<(), i32> {
        let place = self.place(n)?;
        self.numbers[n as usize] = None;
        if let Some(Some(open)) = self.opens.get_mut(place) {
            open.refs -= 1;
        }
        self.forget(place);
        Ok(())
    }

    /// If nobody has it.
    fn forget(&mut self, place: usize) {
        if self.opens[place].as_ref().is_none_or(|o| o.refs > 0) {
            return;
        }
        if let Some(Open { kind: Kind::File(i), .. }) = self.opens[place].take()
            && let Some(Some(image)) = self.images.get_mut(i)
        {
            image.refs -= 1;
            self.drop_image(i);
        }
    }

    /// Whether so many bytes more may be kept. `spare`: what there is for all.
    pub fn has_room(&self, more: usize, spare: usize) -> bool {
        self.kept(|_| true).saturating_add(more) <= MOST_ALL && more <= spare
    }

    fn kept(&self, of: impl Fn(&Data) -> bool) -> usize {
        let kept = |d: &Data| match d {
            Data::Far { piece, .. } => piece.len(),
            Data::Whole { data, .. } => data.len(),
            Data::Flows { rest, .. } => rest.len(),
        };
        self.images.iter().flatten().map(|i| &i.data).filter(|d| of(d)).map(kept).sum()
    }

    /// A piece of this one is to come: those of others go, if there are many. They can be read again.
    pub fn make_way(&mut self, image: usize) {
        if self.kept(|d| matches!(d, Data::Far { .. })) < MOST_READ {
            return;
        }
        for (i, other) in self.images.iter_mut().enumerate() {
            if let Some(Image { data: Data::Far { piece, .. }, .. }) = other
                && i != image
            {
                *piece = Vec::new();
            }
        }
    }

    /// Whether one more folder may be listed.
    pub fn may_list(&self) -> bool {
        let listed = |o: &Open| if let Kind::Folder { entries: Some(all), .. } = &o.kind { all.len() } else { 0 };
        self.opens.iter().flatten().map(listed).sum::<usize>() <= MOST_LISTED
    }
}
