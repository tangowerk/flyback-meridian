//! Files and folders on a FAT16, FAT32 or exFAT medium, with long names, for the shell.
//!
//! Every operation goes on in steps of one block of the card, or of a few that follow each other, so that the main loop turns in between: ask the same again until
//! the answer is there. The power may go after every block. What an operation needs is written first where nobody sees it, then one
//! block makes it count, then what isn't used any more is given back. So at worst some clusters are lost; other files never change.
//! Moving to another folder needs two such blocks: for a moment the file has two names, and a mark that keeps its contents
//! from being given back with one of them. The same mark helps when a file takes the place of another one.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod card;
mod exchange;
mod exdir;
pub mod exfat;
mod exwork;
mod folder;
pub mod image;
mod moving;
mod name;
mod work;

pub use folder::dos_time;
pub use name::{CP437, is_name};

use alloc::{boxed::Box, rc::Rc, string::String, vec::Vec};
use core::cell::Cell;
use card::Core;
pub use exchange::{exchange, wait};
use core::pin::Pin;
pub use moving::{Ask, Moving};
use core::task::{Context, Poll, Waker};
use embedded_sdmmc::{Block, BlockDevice, BlockIdx};
use flyback_home::{Entry, Fault, Room, Zone};

/// A card that needn't be waited for while it stores a block, which takes some of them 20 ms now and then. One that only has what a
/// `BlockDevice` has is asked for a single block at a time.
pub trait Device: BlockDevice {
    /// Hands the card one block. Nothing else is asked of it until `stored` says yes, except by somebody new: then it waits.
    fn begin(&self, block: &Block, at: BlockIdx) -> core::result::Result<(), Self::Error> {
        self.write(core::slice::from_ref(block), at)
    }

    /// The same with `count` blocks that follow each other: `data` from byte `from` on. No more than `writes`. As long as they are on their
    /// way the device keeps `data`. If the power goes, any of them may be there.
    fn begin_many(&self, data: &Rc<[u8]>, from: usize, count: usize, at: BlockIdx) -> core::result::Result<(), Self::Error> {
        for (piece, at) in data[from..][..count * card::BLOCK].as_chunks().0.iter().zip(at.0..) {
            let mut block = Block::new();
            block.contents = *piece;
            self.write(core::slice::from_ref(&block), BlockIdx(at))?;
        }
        Ok(())
    }

    /// Goes on with what `begin` or `begin_many` has begun. True: all of it is stored.
    fn stored(&self) -> core::result::Result<bool, Self::Error> {
        Ok(true)
    }

    /// Whether it takes a block now. False: it reads something that nobody has to wait for; ask again. `begin` would wait in place.
    fn is_free(&self) -> bool {
        true
    }

    /// Whatever was handed over before must be on the medium for good before anything that is handed over later. For devices that have a cache
    /// or put blocks together; doesn't wait.
    fn barrier(&self) {}

    /// Whether a piece of so many bytes at the end of a file is only sure to be there when whoever wrote it has asked for that: then the file gets
    /// its new length now and then, and not with every piece. See `Files::settle`.
    fn is_lazy(&self, _len: usize) -> bool {
        false
    }

    /// Reads blocks that follow each other, no more than `reads`. False: a device that needs a while doesn't have them yet; ask the same again.
    fn fetch(&self, blocks: &mut [Block], at: BlockIdx) -> core::result::Result<bool, Self::Error> {
        self.read(blocks, at).map(|()| true)
    }

    /// How many blocks may be read in one step: a turn of the main loop waits for them.
    fn reads(&self) -> usize {
        1
    }

    /// How many `begin_many` takes at once.
    fn writes(&self) -> usize {
        1
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error<E> {
    /// The card doesn't answer. Nothing that is remembered counts any more: begin anew with other `Files`.
    Card(E),
    Fault(Fault),
}

impl<E> From<Fault> for Error<E> {
    fn from(fault: Fault) -> Self {
        Self::Fault(fault)
    }
}

/// See `Files::watch`.
pub const LOST: u32 = u32::MAX;

/// Blocks one after the other: the first one, and how many.
pub type Run = (u32, u32);

/// `Kind::Game` is for the caller to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub entry: Entry,
    /// Where the contents begin, as `Files::contents` wants it: nothing else can be done with it.
    pub cluster: u32,
    /// The time as it stands on the card, whatever zone is set: it stays the same as long as nobody writes to the file.
    pub stamp: u64,
}

impl Found {
    /// The size for whoever has no use for files of 4 GB and more: those are as large as can be.
    pub fn size(&self) -> u32 {
        u32::try_from(self.entry.size).unwrap_or(u32::MAX)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Request {
    List(String),
    Find(String),
    Read(String, u64, usize),
    /// Where the contents begin and their size; from where, and how much.
    Contents(u32, u64, u64, usize),
    Write(String, u64, Rc<[u8]>),
    Patch(String, u64, Rc<[u8]>),
    /// All of the file.
    Keep(String, Rc<[u8]>),
    /// A path and bytes.
    Reserve(String, u64),
    MakeFolder(String),
    Remove(String),
    Rename(String, String),
    Replace(String, String),
    /// True: counted, whatever is noted.
    Room(bool),
    Tidy,
    Settle,
}

impl Request {
    pub fn only_reads(&self) -> bool {
        matches!(self, Request::List(_) | Request::Find(_) | Request::Read(..) | Request::Contents(..) | Request::Room(_))
    }
}

pub(crate) enum Done {
    List(Vec<Found>),
    Found(Found),
    Data(Vec<u8>),
    Room(Room),
    Runs(Vec<Run>),
    Nothing,
}

type Result<T, E> = core::result::Result<T, Error<E>>;
type Work<E> = Pin<Box<dyn Future<Output = Result<Done, E>>>>;
/// `Pending`: ask the same again. Whoever asks something else gives up what was begun, which is as if the power had gone.
pub type Answer<T, E> = Poll<Result<T, E>>;

enum Job<E> {
    Working(Work<E>),
    Finished(Result<Done, E>),
}

/// Nobody else may write to the card's tables and folders while these are in use: they remember some of them. After somebody
/// did, begin with new ones.
pub struct Files<D: Device> {
    core: Rc<Core<D>>,
    job: Option<(Request, Job<D::Error>)>,
    /// What had an answer that nobody has fetched when `reserve` came in between.
    aside: Option<(Request, Job<D::Error>)>,
    /// A name of the system's that what is begun now may change. It stays with that until it is done, whoever goes on with it.
    pub(crate) mine: Option<String>,
}

impl<D: Device + 'static> Files<D> {
    /// Reads nothing yet.
    pub fn new(device: D) -> Self {
        Self { core: Rc::new(Core::new(device)), job: None, aside: None, mine: None }
    }

    /// Begins anew with a card that was started again, or that somebody else has changed. What had no answer yet is begun again when it is
    /// asked for, unless it counts already. `same`: it is the card of before, and still has what no folder knows yet.
    pub fn renew(&mut self, device: D, same: bool) {
        let committed = self.is_committed();
        let core = Core::new(device);
        if same {
            core.tail.swap(&self.core.tail);
            core.doubts.set(core.tail.borrow().is_some());
        }
        core.time.set(self.core.time.get());
        core.zone.set(self.core.zone.get());
        core.place.swap(&self.core.place);
        self.core = Rc::new(core);
        self.job = self.job.take().and_then(|(request, job)| match job {
            // This one has more to say than that it is done, and can be asked for twice.
            Job::Working(_) if committed && !matches!(request, Request::Reserve(..)) => Some((request, Job::Finished(Ok(Done::Nothing)))),
            Job::Working(_) => None,
            done => Some((request, done)),
        });
    }

    /// `place` has a block of a file that somebody else reads, past this. It becomes `LOST` when that is given back, before anybody can get
    /// it: the file is removed, shorter or a new one. As long as it doesn't, what follows that block is still the same.
    pub fn watch(&self, place: Rc<Cell<u32>>) {
        *self.core.place.borrow_mut() = place;
    }

    /// Seconds since 1970 for whatever is written from now on, 0: unknown. On the card is what a clock in this zone shows, as other systems
    /// have it, and what is read is taken for that.
    pub fn set_time(&self, seconds: u64, zone: Zone) {
        self.core.time.set(zone.local(seconds));
        self.core.zone.set(zone);
    }

    /// In the order they are to be shown in: folders first, then by name.
    pub fn list(&mut self, path: &str) -> Answer<Vec<Found>, D::Error> {
        self.ask(|r| matches!(r, Request::List(p) if p == path), || Request::List(path.into())).map_ok(|done| if let Done::List(list) = done { list } else { Vec::new() })
    }

    pub fn find(&mut self, path: &str) -> Answer<Found, D::Error> {
        self.ask(|r| matches!(r, Request::Find(p) if p == path), || Request::Find(path.into())).map(|done| match done? {
            Done::Found(found) => Ok(found),
            _ => Err(Fault::NotFound.into()),
        })
    }

    /// How many bytes there were at `from`; 0: the end.
    pub fn read(&mut self, path: &str, from: u64, buffer: &mut [u8]) -> Answer<usize, D::Error> {
        let len = buffer.len();
        let answer = self.ask(|r| matches!(r, Request::Read(p, f, l) if p == path && *f == from && *l == len), || Request::Read(path.into(), from, len));
        answer.map_ok(|done| {
            let Done::Data(data) = done else { return 0 };
            buffer[..data.len()].copy_from_slice(&data);
            data.len()
        })
    }

    /// Like `read`, for contents whose place is known: `Found::cluster` and the size.
    pub fn contents(&mut self, cluster: u32, size: u64, from: u64, buffer: &mut [u8]) -> Answer<usize, D::Error> {
        let len = buffer.len();
        let same = Request::Contents(cluster, size, from, len);
        self.ask(|r| *r == same, || same.clone()).map_ok(|done| {
            let Done::Data(data) = done else { return 0 };
            buffer[..data.len()].copy_from_slice(&data);
            data.len()
        })
    }

    /// Makes the file if there is none. `from` is 0 (a new file, whatever was there), or where the last writing ended. The file ends
    /// behind `data`.
    pub fn write(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<(), D::Error> {
        self.change(|r| matches!(r, Request::Write(p, f, d) if p == path && *f == from && **d == *data), || Request::Write(path.into(), from, data.into()))
    }

    /// Into a file that is there, whose length stays: a hard disk. Block by block in its place: a power cut leaves some old, some new.
    /// The time of the file stays, by which a state of a machine knows it. Nothing (`data`) gives it another one: whoever knew it doesn't any more.
    pub fn patch(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<(), D::Error> {
        self.change(|r| matches!(r, Request::Patch(p, f, d) if p == path && *f == from && **d == *data), || Request::Patch(path.into(), from, data.into()))
    }

    /// A file of the system's own in the root, which the others here can't change, and that is always as long: block by block in its place, so
    /// that no table and no folder changes. One that isn't there or is shorter is made anew. Read again afterwards.
    pub fn keep(&mut self, path: &str, data: &[u8]) -> Answer<(), D::Error> {
        self.mine = Some(path.trim_start_matches('/').into());
        let done = self.change(|r| matches!(r, Request::Keep(p, d) if p == path && **d == *data), || Request::Keep(path.into(), data.into()));
        self.mine = None;
        done
    }

    /// Where the first `size` bytes of a file lie, for whoever writes them past this. Makes the file and its folders, or makes it longer, if it has
    /// to be: what is in the new part then is left from others. One that is long enough isn't touched. Not on exFAT.
    pub fn reserve(&mut self, path: &str, size: u64) -> Answer<Vec<Run>, D::Error> {
        // A note of what is free isn't kept: it is old as soon as this has taken its clusters.
        if let Some((request, Job::Finished(_))) = &self.job
            && !matches!(request, Request::Reserve(..) | Request::Tidy)
        {
            self.aside = self.job.take();
        }
        let answer = self.ask(|r| matches!(r, Request::Reserve(p, s) if p == path && *s == size), || Request::Reserve(path.into(), size));
        if answer.is_ready() {
            self.job = self.aside.take();
        }
        answer.map_ok(|done| if let Done::Runs(runs) = done { runs } else { Vec::new() })
    }

    pub fn make_folder(&mut self, path: &str) -> Answer<(), D::Error> {
        self.change(|r| matches!(r, Request::MakeFolder(p) if p == path), || Request::MakeFolder(path.into()))
    }

    /// A file, or an empty folder.
    pub fn remove(&mut self, path: &str) -> Answer<(), D::Error> {
        self.change(|r| matches!(r, Request::Remove(p) if p == path), || Request::Remove(path.into()))
    }

    /// The same, also for a name in the root that belongs to the system.
    pub fn remove_own(&mut self, path: &str) -> Answer<(), D::Error> {
        self.mine = Some(path.trim_start_matches('/').into());
        let done = self.remove(path);
        self.mine = None;
        done
    }

    /// Within one folder or to another one.
    pub fn rename(&mut self, from: &str, to: &str) -> Answer<(), D::Error> {
        self.change(|r| matches!(r, Request::Rename(a, b) if a == from && b == to), || Request::Rename(from.into(), to.into()))
    }

    /// Like `rename` in the root, also for a name that the bootloader looks for.
    pub fn fit(&mut self, from: &str, to: &str) -> Answer<(), D::Error> {
        self.mine = Some(to.trim_start_matches('/').into());
        let done = self.rename(from, to);
        self.mine = None;
        done
    }

    /// Like `rename`, but a file that is at `to` makes way. Whenever the power goes, `to` has either all of its old contents or all of the
    /// new ones; `from` may be left over.
    pub fn replace(&mut self, from: &str, to: &str) -> Answer<(), D::Error> {
        self.change(|r| matches!(r, Request::Replace(a, b) if a == from && b == to), || Request::Replace(from.into(), to.into()))
    }

    /// Free and all bytes, counted. The first time the whole table is read: 4 MB for 32 GB. Who asks for something else in between loses
    /// nothing of it, the counting goes on where it was.
    pub fn room(&mut self) -> Answer<Room, D::Error> {
        self.ask_room(true)
    }

    /// The same at once on a large card with a note of it, else counted.
    pub fn room_noted(&mut self) -> Answer<Room, D::Error> {
        self.ask_room(false)
    }

    fn ask_room(&mut self, counted: bool) -> Answer<Room, D::Error> {
        self.ask(|r| *r == Request::Room(counted), || Request::Room(counted)).map_ok(|done| if let Done::Room(room) = done { room } else { Room::default() })
    }

    /// The kind of file system, once something was read.
    pub fn kind(&self) -> Option<&'static str> {
        self.core.kind()
    }

    /// Notes on the card how much is free. Other systems want to know, but it can wait until nobody writes any more.
    pub fn tidy(&mut self) -> Answer<(), D::Error> {
        self.change(|r| *r == Request::Tidy, || Request::Tidy)
    }

    /// Whether a file has more than its folder knows: only on a lazy device.
    pub fn is_behind(&self) -> bool {
        self.core.is_behind()
    }

    /// How long that file is, for whoever wants to see whether it still grows.
    pub fn behind(&self) -> Option<u64> {
        self.core.behind()
    }

    /// Tells the folder of it. After that the device has everything, whether it has stored it or not.
    pub fn settle(&mut self) -> Answer<(), D::Error> {
        if self.is_behind() || self.is_settling() { self.change(|r| *r == Request::Settle, || Request::Settle) } else { Poll::Ready(Ok(())) }
    }

    /// `settle` is begun, or its answer waits to be fetched.
    pub fn is_settling(&self) -> bool {
        self.job.as_ref().is_some_and(|(r, _)| *r == Request::Settle)
    }

    /// The next piece of a file that grows tells its folder. For whoever has a clock: a file shouldn't be behind for long.
    pub fn hurry(&self) {
        self.core.hurry.set(self.is_behind());
    }

    /// `tidy` is begun and has no answer yet.
    pub fn is_tidying(&self) -> bool {
        self.is_busy() && self.job.as_ref().is_some_and(|(r, _)| *r == Request::Tidy)
    }

    pub fn is_untidy(&self) -> bool {
        self.core.is_untidy()
    }

    /// Something is begun and has no answer yet.
    pub fn is_busy(&self) -> bool {
        matches!(self.job, Some((_, Job::Working(_))))
    }

    /// Like `is_busy`, or the answer waits to be fetched.
    pub fn is_in_use(&self) -> bool {
        self.job.is_some()
    }

    /// Like `is_busy`, and it changes the card.
    pub fn is_changing(&self) -> bool {
        self.is_busy() && self.job.as_ref().is_some_and(|(r, _)| !r.only_reads())
    }

    /// Goes on a step with what is begun, whoever has asked for it. The answer waits.
    pub fn go_on(&mut self) {
        self.step();
    }

    /// Goes on with what is begun until there is an answer, which waits for whoever asks for it.
    pub fn finish(&mut self) {
        while self.is_busy() {
            self.step();
        }
    }

    /// What was begun already counts, also if it can't be ended any more.
    pub fn is_committed(&self) -> bool {
        self.job.is_some() && self.core.committed.get()
    }

    /// One block of the card at most, or as many as it takes at once.
    fn step(&mut self) {
        if let Some((_, job)) = &mut self.job
            && let Job::Working(work) = job
            && let Poll::Ready(done) = work.as_mut().poll(&mut Context::from_waker(Waker::noop()))
        {
            *job = Job::Finished(done);
        }
    }

    fn change(&mut self, same: impl Fn(&Request) -> bool, make: impl FnOnce() -> Request) -> Answer<(), D::Error> {
        self.ask(same, make).map_ok(|_| ())
    }

    fn ask(&mut self, same: impl Fn(&Request) -> bool, make: impl FnOnce() -> Request) -> Answer<Done, D::Error> {
        if let Some((_, Job::Finished(done))) = self.aside.take_if(|(request, _)| same(request)) {
            return Poll::Ready(done);
        }
        if self.job.as_ref().is_none_or(|(request, _)| !same(request)) {
            // Half of a change would leave clusters that nobody has. It takes a few steps more.
            if self.is_busy() && self.core.halfway.get() {
                self.step();
                return Poll::Pending;
            }
            let (request, core) = (make(), self.core.clone());
            // Nobody came back for it while there was time: what it says may not be true any more.
            if !matches!(request, Request::Reserve(..)) {
                self.aside = None;
            }
            // The one before is gone, and what it had in mind with it.
            self.job = None;
            core.forget();
            core.committed.set(false);
            core.halfway.set(false);
            core.mine.replace(self.mine.clone());
            let copy = request.clone();
            let work = async move {
                let done = core.run(copy).await;
                if done.is_err() {
                    core.forget();
                }
                done
            };
            self.job = Some((request, Job::Working(Box::pin(work))));
        }
        self.step();
        match self.job.take() {
            Some((_, Job::Finished(done))) => Poll::Ready(done),
            job => {
                self.job = job;
                Poll::Pending
            }
        }
    }
}
