//! Flyback's own files move from the root and `/ssh` to `/system` (`flyback_home::places`), and older kernels still find theirs.
//!
//! Until a kernel that knows `/system` counts, the old places do: each start copies them anew, and what is set meanwhile goes to both. So a trial
//! that fails, and a kernel that is only tried from RAM, change nothing. When it counts (`counts`) that is noted, and from then on `/system` always
//! wins, whatever an older kernel does to its own files later. The old ones stay as a copy: they follow what is changed here, and what is taken back
//! here is gone there, too, or an older kernel would let somebody in who was thrown out. New ones aren't made any more. `drops` removes them.
//!
//! The power may go at any time. Each file is written beside the one before, and takes its place in one step; the note comes when all are here and
//! were read again. Whatever was missed is made up for at the next start.

use crate::{Answer, Device, Files};
use alloc::{boxed::Box, format, rc::Rc, string::{String, ToString}, vec, vec::Vec};
use core::cell::{Cell, RefCell};
use core::future::poll_fn;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use flyback_home::{Fault, places::{self, Before, FOLDERS, MOVED, OLD_FOLDERS, OLD_SETTINGS, TEXTS}};

/// Read or written at once.
const PIECE: usize = 4096;
/// None of these files is longer.
const LONGEST: usize = 256 << 10;

type Result<T> = core::result::Result<T, Fault>;

/// What is to be done on the card. `put` does it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Read(String, u64),
    Write(String, u64, Rc<[u8]>),
    Replace(String, String),
    Remove(String),
    MakeFolder(String),
}

impl Ask {
    /// Ask the same again until there is an answer. Bytes only of `Read`.
    pub fn put<D: Device + 'static>(&self, files: &mut Files<D>) -> Answer<Vec<u8>, D::Error> {
        let done = match self {
            Ask::Read(path, from) => {
                let mut data = vec![0; PIECE];
                return files.read(path, *from, &mut data).map_ok(|n| {
                    data.truncate(n);
                    data
                });
            }
            Ask::Write(path, from, data) => files.write(path, *from, data),
            Ask::Replace(from, to) => files.replace(from, to),
            Ask::Remove(path) => files.remove_own(path),
            Ask::MakeFolder(path) => files.make_folder(path),
        };
        done.map_ok(|()| Vec::new())
    }
}

/// What the note says.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// There is none.
    Untouched,
    /// All that is here was copied from the old places, which still count.
    Copied,
    /// What is here counts.
    Moved,
    /// And the old places are gone.
    Alone,
}

const STATES: [(State, &str); 3] = [(State::Copied, "copied"), (State::Moved, "moved"), (State::Alone, "alone")];

impl State {
    fn read(text: Option<Vec<u8>>) -> Self {
        let Some(text) = text else { return State::Untouched };
        let word = core::str::from_utf8(&text).ok().and_then(|t| t.lines().find_map(|l| l.strip_prefix("state: "))).map(str::trim);
        // One that nobody understands is from a later kernel.
        STATES.iter().find(|s| Some(s.1) == word).map_or(State::Moved, |s| s.0)
    }

    fn text(self) -> String {
        let word = STATES.iter().find(|s| s.0 == self).map_or("", |s| s.1);
        format!("Flyback keeps here what it needs itself. Until 2026 that was in the root and in /ssh. This says how far the move is: leave it as it is.\nstate: {word}\n")
    }
}

#[derive(Default)]
struct Desk {
    ask: RefCell<Option<Ask>>,
    answer: RefCell<Option<Result<Vec<u8>>>>,
    /// Whether those who need the files can have them.
    ready: Cell<bool>,
    /// All old ones were copied in this start. Only then a file that isn't here was taken back.
    whole: Cell<bool>,
    counts: Cell<bool>,
    /// The new place counts, also after this start.
    moved: Cell<bool>,
    drops: Cell<bool>,
    changed: Cell<bool>,
    idle: Cell<bool>,
    log: RefCell<Vec<String>>,
}

impl Desk {
    async fn ask(&self, ask: Ask) -> Result<Vec<u8>> {
        *self.ask.borrow_mut() = Some(ask);
        poll_fn(|_| self.answer.borrow_mut().take().map_or(Poll::Pending, Poll::Ready)).await
    }

    /// `None`: there is no such file.
    async fn read(&self, path: &str) -> Result<Option<Vec<u8>>> {
        let mut all = Vec::new();
        loop {
            match self.ask(Ask::Read(path.into(), all.len() as u64)).await {
                Ok(some) if some.is_empty() => return Ok(Some(all)),
                Ok(some) => all.extend(some),
                Err(Fault::NotFound) => return Ok(None),
                Err(why) => return Err(why),
            }
            if all.len() > LONGEST {
                return Err(Fault::Other(format!("{path} is too long")));
            }
        }
    }

    /// Whenever the power goes, it has all of the old contents or all of the new ones.
    async fn write(&self, path: &str, data: &[u8]) -> Result<()> {
        let new = format!("{path}.new");
        // An empty file has one piece, too.
        let mut at = 0;
        loop {
            let piece = &data[at..data.len().min(at + PIECE)];
            self.ask(Ask::Write(new.clone(), at as u64, piece.into())).await?;
            at += piece.len();
            if at == data.len() {
                break;
            }
        }
        self.ask(Ask::Replace(new, path.into())).await.map(|_| ())
    }

    async fn remove(&self, path: &str) -> Result<bool> {
        match self.ask(Ask::Remove(path.into())).await {
            Ok(_) => Ok(true),
            Err(Fault::NotFound) => Ok(false),
            Err(why) => Err(why),
        }
    }

    async fn make_folder(&self, path: &str) -> Result<()> {
        match self.ask(Ask::MakeFolder(path.into())).await {
            Ok(_) | Err(Fault::Exists) => Ok(()),
            Err(why) => Err(why),
        }
    }

    fn say(&self, text: String) {
        self.log.borrow_mut().push(text);
    }

    /// From the old place. `again`: what is here came from there.
    async fn fetch(&self, b: &Before, again: bool) -> Result<()> {
        let Some(old) = self.read(b.old).await? else {
            if again && b.is_own {
                self.remove(b.now).await?;
            }
            return Ok(());
        };
        if self.read(b.now).await?.as_ref() == Some(&old) {
            return Ok(());
        }
        self.write(b.now, &old).await?;
        if self.read(b.now).await? != Some(old) { Err(Fault::Other(format!("{}: the copy isn't the same", b.now))) } else { Ok(()) }
    }

    /// To the old place. `makes`: also if there is none.
    async fn follow(&self, b: &Before, makes: bool) -> Result<()> {
        let (now, old) = (self.read(b.now).await?, self.read(b.old).await?);
        match (now, old) {
            (Some(now), old) if old.as_ref() != Some(&now) && (makes || old.is_some()) => {
                if old.is_none() && let Some(folder) = OLD_FOLDERS.iter().find(|f| b.old.starts_with(*f)) {
                    self.make_folder(folder).await?;
                }
                self.write(b.old, &now).await?;
                self.say(format!("{} is as {} again", b.old, b.now));
            }
            (None, Some(_)) if self.whole.get() => {
                self.remove(b.old).await?;
                self.say(format!("{} is gone, as {} is", b.old, b.now));
            }
            _ => {}
        }
        Ok(())
    }

    /// Removes the old places.
    async fn drop_old(&self, all: &[Before]) -> Result<()> {
        for path in all.iter().map(|b| b.old) {
            self.remove(path).await?;
            self.remove(&format!("{path}.new")).await?;
        }
        for path in OLD_SETTINGS {
            self.remove(path).await?;
        }
        for folder in OLD_FOLDERS {
            match self.remove(folder).await {
                // Somebody has put something else there.
                Ok(_) | Err(Fault::NotEmpty) => {}
                Err(why) => return Err(why),
            }
        }
        Ok(())
    }

    async fn work(&self, all: &[Before]) -> Result<()> {
        let mut state = State::read(self.read(MOVED).await?);
        if !self.ready.get() && matches!(state, State::Untouched | State::Copied) {
            for folder in FOLDERS {
                self.make_folder(folder).await?;
            }
            let again = state == State::Copied;
            if !again {
                self.write(MOVED, State::Copied.text().as_bytes()).await?;
                state = State::Copied;
            }
            let mut done = Ok(());
            for b in all {
                if let Err(why) = self.fetch(b, again).await {
                    if why == Fault::NoCard {
                        return Err(why);
                    }
                    // The others are of use without it.
                    self.say(format!("{} doesn't come to {}: {why}", b.old, b.now));
                    done = Err(why);
                }
            }
            done?;
            self.whole.set(true);
            // Somebody may have put something here before this kernel came: the next start shall find it in the old place, too.
            self.changed.set(!again);
        } else if !self.ready.get() {
            self.whole.set(true);
            // An older kernel may have been here, or the power went before the last change was in both places.
            self.changed.set(state == State::Moved);
        }
        self.ready.set(true);
        loop {
            self.moved.set(state != State::Copied);
            if state != State::Alone && self.changed.take() {
                for b in all.iter().filter(|b| b.is_own) {
                    let done = self.follow(b, state == State::Copied).await;
                    if done == Err(Fault::NoCard) {
                        self.changed.set(true);
                    }
                    done?;
                }
            } else if state == State::Copied && self.whole.get() && self.counts.get() {
                for (old, now) in TEXTS {
                    match self.ask(Ask::Replace(old.into(), now.into())).await {
                        Err(Fault::NoCard) => return Err(Fault::NoCard),
                        Err(why) if why != Fault::NotFound => self.say(format!("{old} stays where it is: {why}")),
                        _ => {}
                    }
                }
                self.write(MOVED, State::Moved.text().as_bytes()).await?;
                state = State::Moved;
                self.say(format!("Flyback's own files are in {}", places::SYSTEM));
            } else if state == State::Moved && self.drops.get() {
                self.drop_old(all).await?;
                self.write(MOVED, State::Alone.text().as_bytes()).await?;
                state = State::Alone;
                self.say("the copies for older kernels are gone".to_string());
            } else {
                self.idle.set(true);
                poll_fn(|_| if self.idle.get() { Poll::Pending } else { Poll::Ready(()) }).await;
            }
        }
    }
}

type Flow = Pin<Box<dyn Future<Output = Result<()>>>>;

pub struct Moving {
    desk: Rc<Desk>,
    flow: Option<Flow>,
    usb: bool,
}

impl Moving {
    /// `usb`: Flyback was started from a USB disk.
    pub fn new(usb: bool) -> Self {
        Self { desk: Rc::default(), flow: None, usb }
    }

    /// Goes on by a step. `act` does on the card what it is asked for, see `Ask::put`. False: the card doesn't answer. It is begun again with the
    /// next call, which can wait.
    pub fn poll(&mut self, act: impl FnOnce(&Ask) -> Poll<Result<Vec<u8>>>) -> bool {
        if self.is_idle() {
            return true;
        }
        let ask = self.desk.ask.borrow().clone();
        if let Some(ask) = ask {
            let Poll::Ready(done) = act(&ask) else { return true };
            *self.desk.ask.borrow_mut() = None;
            *self.desk.answer.borrow_mut() = Some(done);
        }
        let flow = self.flow.get_or_insert_with(|| {
            let (desk, usb) = (self.desk.clone(), self.usb);
            Box::pin(async move { desk.work(&places::before(usb)).await })
        });
        let Poll::Ready(done) = flow.as_mut().poll(&mut Context::from_waker(Waker::noop())) else { return true };
        self.flow = None;
        let Err(why) = done else { return true };
        if why == Fault::NoCard {
            return false;
        }
        self.desk.say(why.to_string());
        // Whoever waits gets what there is. Tried again when something is changed, and at the next start.
        self.desk.ready.set(true);
        self.desk.idle.set(true);
        true
    }

    /// Whether the files can be used now. Before, nobody may read or write there.
    pub fn is_ready(&self) -> bool {
        self.desk.ready.get()
    }

    /// Whether nothing is left to be done.
    pub fn is_idle(&self) -> bool {
        self.desk.idle.get()
    }

    /// Whether what is new needn't come to the old places any more.
    pub fn is_moved(&self) -> bool {
        self.desk.moved.get()
    }

    /// This kernel starts from the card from now on.
    pub fn counts(&self) {
        if !self.desk.counts.replace(true) {
            self.desk.idle.set(false);
        }
    }

    /// The old places go. Not before the newest settings are here.
    pub fn drops(&self) {
        if !self.desk.drops.replace(true) {
            self.desk.idle.set(false);
        }
    }

    /// Somebody has changed one of the files, see `places::is_followed`.
    pub fn changed(&self) {
        self.desk.changed.set(true);
        self.desk.idle.set(false);
    }

    pub fn take_log(&self) -> Vec<String> {
        self.desk.log.take()
    }
}
