//! What can be done with files. Each question is a future that goes on whenever somebody asks for its answer.

use crate::line::{Answer, Ask, Call, Lost};
use crate::msg::{self, Id, Named, SAME};
use crate::{AGAIN_US, Core, State};
use alloc::{collections::{BinaryHeap, VecDeque}, format, rc::Rc, string::{String, ToString}, vec::Vec};
use core::cell::{Cell, RefCell};
use core::cmp::Reverse;
use core::future::poll_fn;
use core::task::Poll;
use flyback_home::{Entry, Fault, Kind, Room};

/// So much is read before anybody wants it, once somebody reads one piece after the other.
const AHEAD: u64 = 1 << 20;
/// Files that stay open for the next question, and for how long. Nobody else can rename one meanwhile.
const OPENS: usize = 8;
/// So many files are stored by the server at the same time. A disk that is busy needs a second for each, but no longer for all of them.
const STORES: usize = 16;
const REST_US: u64 = 1_000_000;
/// One that is written waits longer: storing it takes time, and the next piece may only be slow.
const WRITTEN_US: u64 = 5_000_000;
/// Names of a folder in one answer, in bytes, and altogether.
const NAMES: usize = 32 << 10;
const MOST_NAMES: usize = 70_000;
/// So many names are put in order in one turn.
const SORTS: usize = 1000;
/// Somebody else has it open for a moment: a server that looks at new files, or a program for backups.
const BUSY_US: u64 = 2_000_000;

const SHARING: u32 = 0xC000_0043;
const NO_MORE: u32 = 0x8000_0006;
const NO_FILE: u32 = 0xC000_000F;
const DENIED: u32 = 0xC000_0022;
const CLOSED: u32 = 0xC000_0128;
const FILE_END: u32 = 0xC000_0011;

/// `Kind::Game` is for the caller to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub entry: Entry,
    /// Of its path in this share: always the same number.
    pub place: u32,
    /// Another one as soon as somebody writes to it, except with `patch`.
    pub stamp: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Ready,
    List(String),
    Find(String),
    Read(String, u64, usize),
    /// `true`: in the middle of a file that stays as long as it is.
    Write(String, u64, Rc<[u8]>, bool),
    Settle(String),
    MakeFolder(String),
    Remove(String),
    Rename(String, String, bool),
    Room,
    Leave,
}

impl Request {
    pub fn only_reads(&self) -> bool {
        matches!(self, Self::Ready | Self::List(_) | Self::Find(_) | Self::Read(..) | Self::Room)
    }
}

pub enum Done {
    List(Vec<Found>),
    Data(Vec<u8>),
    Room(Room),
    Nothing,
}

pub enum Trouble {
    Lost,
    Fault(Fault),
}

impl From<Lost> for Trouble {
    fn from(_: Lost) -> Self {
        Self::Lost
    }
}

impl From<Fault> for Trouble {
    fn from(fault: Fault) -> Self {
        Self::Fault(fault)
    }
}

type Res<T> = Result<T, Trouble>;

fn other(words: impl Into<String>) -> Fault {
    Fault::Other(words.into())
}

/// For a person.
pub fn status(code: u32) -> Fault {
    match code {
        0xC000_0034 | 0xC000_003A | 0xC000_000F => Fault::NotFound,
        0xC000_0035 => Fault::Exists,
        0xC000_0101 => Fault::NotEmpty,
        0xC000_00BA => Fault::IsAFolder,
        0xC000_0103 => Fault::NotAFolder,
        0xC000_0033 | 0xC000_0106 => Fault::BadName,
        0xC000_00A2 | 0xC000_0121 => Fault::ReadOnly,
        0xC000_007F | 0xC000_0044 | 0xC000_0802 => other("there is no room left on the share"),
        DENIED => other("the server doesn't allow it"),
        SHARING | 0xC000_0054 => other("somebody else has it open"),
        0xC000_006D | 0xC000_006A | 0xC000_0064 => other("wrong user or password"),
        0xC000_006E | 0xC000_006F | 0xC000_0070 | 0xC000_0072 | 0xC000_015B => other("the server doesn't let this user in"),
        0xC000_0071 | 0xC000_0224 => other("the password has to be changed first"),
        0xC000_0234 => other("the server has locked this user"),
        code => other(format!("the server says no (error {code:08x})")),
    }
}

/// These say that the server has forgotten us.
fn is_gone(code: u32) -> bool {
    matches!(code, 0xC000_0203 | 0xC000_00C9 | 0xC000_035C | 0xC000_020C)
}

/// A file that is open on the server.
pub struct Open {
    user: u32,
    /// In small letters.
    path: String,
    id: Id,
    writes: bool,
    /// The server lets it have another name while it is open.
    moves: bool,
    /// Not stored for good yet.
    dirty: Cell<bool>,
    /// Whoever writes in the middle of it leaves the time of its last change as it was.
    time: Option<u64>,
    size: Cell<u64>,
    used: Cell<u64>,
    /// Where the last reading ended, and whether it went on from the one before.
    next: Cell<u64>,
    steady: Cell<bool>,
    /// What was asked for from `next` on.
    queue: RefCell<VecDeque<Piece>>,
}

struct Piece {
    from: u64,
    len: usize,
    call: Call,
    /// Once it came: with how much of it is used.
    came: Option<(Answer, usize)>,
}

impl Open {
    pub fn is_dirty(&self) -> bool {
        self.dirty.get()
    }
}

/// As the server wants it: `games\c64`.
fn there(path: &str) -> Result<String, Fault> {
    let path = path.trim_matches('/');
    if path.chars().any(|c| c.is_control() || "\\:*?\"<>|".contains(c)) || path.split('/').any(|p| matches!(p, "." | "..")) {
        return Err(Fault::BadName);
    }
    Ok(path.split('/').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\\"))
}

/// Nobody has a file with such a name.
fn known(path: &str) -> Result<String, Fault> {
    there(path).map_err(|_| Fault::NotFound)
}

fn key(path: &str) -> String {
    path.trim_matches('/').to_lowercase()
}

fn is_inside(path: &str, folder: &str) -> bool {
    folder.is_empty() || path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// FNV-1a; never 0.
fn place(folder: &str, name: &str) -> u32 {
    let path = folder.bytes().chain((!folder.is_empty()).then_some(b'/'));
    path.chain(name.to_lowercase().into_bytes()).fold(0x811C_9DC5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193)).max(1)
}

async fn pause() {
    let mut waited = false;
    poll_fn(|_| if core::mem::replace(&mut waited, true) { Poll::Ready(()) } else { Poll::Pending }).await
}

/// A file that the server is storing and closing. For others it still has the file.
pub struct Closing {
    open: Rc<Open>,
    call: Call,
}

/// Puts away what nobody has used for a while, and looks what became of what was put away before.
pub fn tend(core: &Core) {
    let now = core.now.get();
    while core.closing.borrow().len() < STORES {
        let idle = |o: &Rc<Open>| Rc::strong_count(o) == 1 && now > o.used.get() + if o.writes { WRITTEN_US } else { REST_US };
        let i = core.opens.borrow().iter().position(idle);
        let Some(open) = i.map(|i| core.opens.borrow_mut().swap_remove(i)) else { break };
        core.put_away(open);
    }
    let mut done = Vec::new();
    core.closing.borrow_mut().retain(|c| {
        let is_done = c.call.is_done();
        if is_done {
            done.push((c.open.clone(), c.call.take()));
        }
        !is_done
    });
    for (open, answers) in done {
        match answers.map_err(Trouble::from).and_then(|all| all.iter().try_for_each(|a| core.check(a, &[]))) {
            Ok(()) => {}
            Err(Trouble::Fault(why)) => core.breaks(&open.path, why.to_string()),
            Err(Trouble::Lost) => core.breaks(&open.path, "the connection was lost before it was stored".into()),
        }
    }
}

impl Core {
    fn breaks(&self, path: &str, why: String) {
        self.say(format!("{path}: {why}"));
        let broken = &mut *self.broken.borrow_mut();
        broken.retain(|b| b.0 != path);
        if broken.len() < 64 {
            broken.push((path.into(), why));
        }
    }

    /// The connection is gone.
    pub fn lost(&self, why: &str) {
        self.say(format!("the connection is gone: {why}"));
        *self.state.borrow_mut() = State::Asleep;
        for open in core::mem::take(&mut *self.opens.borrow_mut()) {
            if open.dirty.get() {
                self.breaks(&open.path, format!("the connection was lost before it was stored ({why})"));
            }
        }
    }

    /// Waits for a connection; one that isn't there is made.
    async fn up(&self) -> Result<(), Fault> {
        let (tries, asked) = (self.tries.get(), self.now.get());
        poll_fn(|_| {
            let state = &*self.state.borrow();
            match state {
                State::Up(_) => return Poll::Ready(Ok(())),
                State::Refused(why) => return Poll::Ready(Err(other(why.as_str()))),
                State::Failed(why) if self.tries.get() != tries || asked < self.tried.get() + AGAIN_US => return Poll::Ready(Err(other(why.as_str()))),
                State::Failed(_) | State::Asleep => self.wanted.set(true),
                State::Calls => {}
            }
            Poll::Pending
        })
        .await
    }

    fn call(&self, asks: impl Into<Vec<Ask>>) -> Call {
        self.line.borrow_mut().ask(asks.into(), self.now.get())
    }

    /// Requests that go together: all answers, or the first that isn't good. `fine`: other codes that are no fault.
    async fn all(&self, asks: impl Into<Vec<Ask>>, fine: &[u32]) -> Res<Vec<Answer>> {
        let answers = self.call(asks).answers().await?;
        for a in &answers {
            self.check(a, fine)?;
        }
        Ok(answers)
    }

    fn check(&self, a: &Answer, fine: &[u32]) -> Res<()> {
        match a.status {
            0 => Ok(()),
            s if fine.contains(&s) => Ok(()),
            // Somebody else here has closed the file.
            CLOSED => Err(Trouble::Lost),
            s if is_gone(s) => {
                self.line.borrow_mut().kill("the server has ended the session");
                Err(Trouble::Lost)
            }
            s => Err(status(s).into()),
        }
    }

    fn nonsense<T>(&self) -> Res<T> {
        self.line.borrow_mut().kill("the server's answers make no sense");
        Err(Trouble::Lost)
    }

    fn sense<T>(&self, read: Option<T>) -> Res<T> {
        read.map_or_else(|| self.nonsense(), Ok)
    }

    async fn wait(&self, us: u64) {
        let end = self.now.get() + us;
        poll_fn(|_| if self.now.get() > end { Poll::Ready(()) } else { Poll::Pending }).await;
    }

    /// Several requests about a thing that is opened for them and closed again. The answers without those of opening and closing.
    /// Whoever else has it open may be done with it in a moment.
    async fn with(&self, open: Ask, asks: Vec<Ask>, fine: &[u32]) -> Res<Vec<Answer>> {
        let all: Vec<Ask> = core::iter::once(open).chain(asks).chain([msg::close(&SAME)]).collect();
        let begin = self.now.get();
        let mut answers = loop {
            let answers = self.call(all.clone()).answers().await?;
            if answers.first().is_none_or(|a| a.status != SHARING) || self.now.get() >= begin + BUSY_US {
                break answers;
            }
            self.wait(BUSY_US / 10).await;
        };
        answers.iter().try_for_each(|a| self.check(a, fine))?;
        answers.pop();
        answers.remove(0);
        Ok(answers)
    }

    /// One that opens something. Whoever else has it open may be done with it in a moment.
    async fn create(&self, path: &str, access: u32, share: u32, what: u32, options: u32) -> Res<msg::Opened> {
        let begin = self.now.get();
        loop {
            let a = self.all([msg::create(path, access, share, what, options)], &[SHARING]).await?;
            match a.first() {
                Some(a) if a.status == 0 => return self.sense(msg::opened(a)),
                Some(_) if self.now.get() < begin + BUSY_US => {}
                _ => return Err(status(SHARING).into()),
            }
            self.wait(BUSY_US / 10).await;
        }
    }

    /// Has it closed, and what was written there stored before. Nobody waits for it: what goes wrong is told to the next one who wants to be
    /// sure of it.
    fn put_away(&self, open: Rc<Open>) {
        // Whatever is still on its way for it.
        open.queue.borrow_mut().clear();
        if !open.dirty.take() {
            self.line.borrow_mut().post(msg::close(&open.id), self.now.get());
            return;
        }
        let time = open.time.map(|t| msg::set_written(&open.id, t));
        let asks: Vec<Ask> = [Some(msg::flush(&open.id)), time, Some(msg::close(&open.id))].into_iter().flatten().collect();
        let call = self.call(asks);
        self.closing.borrow_mut().push(Closing { open, call });
    }

    /// Has all files closed that `which` finds, and waits until they are stored.
    async fn quiet(&self, which: impl Fn(&Open) -> bool) {
        loop {
            let i = self.opens.borrow().iter().position(|o| which(o));
            let Some(open) = i.map(|i| self.opens.borrow_mut().swap_remove(i)) else { break };
            self.put_away(open);
        }
        poll_fn(|_| if self.closing.borrow().iter().any(|c| which(&c.open)) { Poll::Pending } else { Poll::Ready(()) }).await;
    }

    async fn keep(&self, user: u32, path: &str, made: msg::Opened, (writes, moves): (bool, bool), time: Option<u64>) -> Rc<Open> {
        while self.opens.borrow().len() >= OPENS {
            let oldest = {
                let opens = &mut *self.opens.borrow_mut();
                let free = opens.iter().enumerate().filter(|(_, o)| Rc::strong_count(o) == 1);
                let i = free.min_by_key(|(_, o)| (o.writes, o.used.get())).map(|(i, _)| i);
                i.map(|i| opens.swap_remove(i))
            };
            let Some(oldest) = oldest else { break };
            self.put_away(oldest);
        }
        let open = Rc::new(Open {
            user, path: key(path), id: made.id, writes, moves, dirty: Cell::new(false), time, size: Cell::new(made.size), used: Cell::new(self.now.get()), next: Cell::new(0), steady: Cell::new(false), queue: RefCell::default(),
        });
        self.opens.borrow_mut().push(open.clone());
        self.room().await;
        open
    }

    /// Whoever writes many small files doesn't wait for the server's disk, but isn't a whole folder ahead of it, either.
    async fn room(&self) {
        poll_fn(|_| if self.closing.borrow().len() > STORES { Poll::Pending } else { Poll::Ready(()) }).await;
    }

    fn known(&self, user: u32, path: &str, writes: bool) -> Option<Rc<Open>> {
        let key = key(path);
        let open = self.opens.borrow().iter().find(|o| o.user == user && o.writes == writes && o.path == key).cloned()?;
        open.used.set(self.now.get());
        Some(open)
    }

    /// How long a file is that is being written here. Some servers only know once it is closed, and that would take as long as storing it.
    fn written(&self, folder: &str, name: &str) -> Option<u64> {
        let (opens, closing) = (self.opens.borrow(), self.closing.borrow());
        let mut all = opens.iter().chain(closing.iter().map(|c| &c.open)).filter(|o| o.writes).peekable();
        all.peek()?;
        let key = key(&format!("{folder}/{name}"));
        all.find(|o| o.path == key).map(|o| o.size.get())
    }

    fn forget(&self, open: &Rc<Open>) {
        self.opens.borrow_mut().retain(|o| !Rc::ptr_eq(o, open));
    }

    async fn read(&self, user: u32, path: &str, from: u64, len: usize) -> Res<Vec<u8>> {
        let open = match self.known(user, path, false) {
            Some(open) => open,
            None => {
                let made = self.create(&known(path)?, msg::READS, msg::SHARE_ALL, msg::OPEN, msg::NO_FOLDER).await?;
                self.keep(user, path, made, (false, false), None).await
            }
        };
        let done = self.read_open(&open, from, len).await;
        open.used.set(self.now.get());
        if done.is_err() {
            // The next one looks at it anew.
            self.forget(&open);
            self.put_away(open);
        }
        done
    }

    async fn read_open(&self, open: &Open, from: u64, len: usize) -> Res<Vec<u8>> {
        let size = open.size.get();
        let len = size.saturating_sub(from).min(len as u64) as usize;
        let end = from + len as u64;
        let mut out = Vec::with_capacity(len);
        if open.next.replace(from) != from {
            open.queue.borrow_mut().clear();
            open.steady.set(false);
        } else if from > 0 {
            open.steady.set(true);
        }
        while out.len() < len {
            self.fill(open, end);
            let Some(call) = open.queue.borrow().front().map(|p| p.call.clone()) else { return self.nonsense() };
            poll_fn(|_| if call.is_done() { Poll::Ready(()) } else { Poll::Pending }).await;
            let mut queue = open.queue.borrow_mut();
            let Some(piece) = queue.front_mut() else { return self.nonsense() };
            if piece.came.is_none() {
                let Some(answer) = call.take()?.pop() else { return self.nonsense() };
                self.check(&answer, &[FILE_END])?;
                piece.came = Some((answer, 0));
            }
            let Some((answer, used)) = &mut piece.came else { return self.nonsense() };
            let data = if answer.status == FILE_END { &[] } else { self.sense(msg::data(answer))? };
            if data.is_empty() {
                return Err(other("it has become shorter while it was read").into());
            }
            if data.len() > piece.len {
                return self.nonsense();
            }
            let n = (data.len() - *used).min(len - out.len());
            out.extend_from_slice(&data[*used..*used + n]);
            *used += n;
            open.next.set(open.next.get() + n as u64);
            if *used == data.len() {
                let short = data.len() < piece.len;
                queue.pop_front();
                if short {
                    // The rest has to be asked for again.
                    queue.clear();
                }
            }
        }
        // The next ones come while somebody works with these.
        self.fill(open, end);
        Ok(out)
    }

    /// Asks for everything up to `end`, and some more if somebody reads on and on.
    fn fill(&self, open: &Open, end: u64) {
        let steady = open.steady.get();
        let end = if steady { (end + AHEAD).min(open.size.get()) } else { end };
        let queue = &mut *open.queue.borrow_mut();
        let mut at = queue.back().map_or(open.next.get(), |p| p.from + p.len as u64);
        while at < end {
            let most = if steady { open.size.get() } else { end };
            let len = (most - at).min(self.most_read.get() as u64) as usize;
            queue.push_back(Piece { from: at, len, call: self.call([msg::read(&open.id, at, len)]), came: None });
            at += len as u64;
        }
    }

    async fn write(&self, user: u32, path: &str, from: u64, data: &[u8], patches: bool) -> Res<()> {
        let mut open = self.known(user, path, true).filter(|o| o.time.is_some() == patches);
        if from == 0 && !patches {
            let name = there(path)?;
            let key = key(path);
            self.quiet(|o| o.path == key).await;
            self.is_new(&key);
            let begin = |access| self.create(&name, access, msg::SHARE_READ, msg::EMPTY, msg::NO_FOLDER);
            let (made, moves) = match begin(msg::WRITES_AND_MOVES).await {
                // Perhaps only that it could get another name.
                Err(Trouble::Fault(why)) if why == status(DENIED) => (begin(msg::WRITES).await?, false),
                made => (made?, true),
            };
            let new = self.keep(user, path, msg::Opened { size: 0, ..made }, (true, moves), None).await;
            // Also an empty one has to be stored.
            new.dirty.set(true);
            open = Some(new);
        }
        let open = match open {
            Some(open) => open,
            None => {
                let key = key(path);
                self.quiet(|o| o.path == key).await;
                if let Some(why) = self.trouble(&key) {
                    return Err(other(why).into());
                }
                let made = self.create(&known(path)?, msg::WRITES, msg::SHARE_READ, msg::OPEN, msg::NO_FOLDER).await?;
                self.keep(user, path, made, (true, false), patches.then_some(made.written)).await
            }
        };
        let end = from.checked_add(data.len() as u64).ok_or(Fault::BadName)?;
        if patches && end > open.size.get() || !patches && from != open.size.get() {
            return Err(other(if patches { "it is shorter than that" } else { "it isn't as long any more as it was" }).into());
        }
        // Whoever reads there may have asked for these bytes already, and knows how long it was.
        self.quiet(|o| !o.writes && o.path == open.path).await;
        open.dirty.set(true);
        let (mut calls, mut at) = (Vec::new(), from);
        for piece in data.chunks(self.most_write.get()) {
            calls.push((piece.len(), self.call([msg::write(&open.id, at, piece)])));
            at += piece.len() as u64;
        }
        // All of them, or the last ones would come behind an error.
        let mut done = Ok(());
        for (len, call) in calls {
            let answers = call.answers().await?;
            let good = answers.first().map_or_else(|| self.nonsense(), |a| {
                self.check(a, &[])?;
                if self.sense(msg::written(a))? == len { Ok(()) } else { Err(other("the server didn't take all of it").into()) }
            });
            done = done.and(good);
        }
        open.used.set(self.now.get());
        if !patches {
            open.size.set(end);
        }
        done
    }

    /// Another file has this name now: what went wrong with the one before isn't told any more.
    #[inline(never)]
    fn is_new(&self, key: &str) {
        self.broken.borrow_mut().retain(|b| b.0 != key);
    }

    /// What went wrong at this path after somebody was told that it was written. It is told once.
    fn trouble(&self, key: &str) -> Option<String> {
        let broken = &mut *self.broken.borrow_mut();
        let i = broken.iter().position(|b| is_inside(&b.0, key))?;
        let (path, why) = broken.swap_remove(i);
        Some(if path == key { why } else { format!("{path}: {why}") })
    }

    async fn settle(&self, path: &str) -> Res<()> {
        let key = key(path);
        self.quiet(|o| o.writes && is_inside(&o.path, &key)).await;
        self.trouble(&key).map_or(Ok(()), |why| Err(other(why).into()))
    }

    async fn list(&self, path: &str, pattern: &str) -> Res<Vec<Found>> {
        let folder = key(path);
        // Whoever asks for one file wants to know its last change, too: that is certain once it is closed.
        if pattern != "*" {
            let file = key(&format!("{folder}/{pattern}"));
            self.quiet(|o| o.writes && o.path == file).await;
        }
        let to_found = |n: Named| {
            let place = place(&folder, &n.name);
            let size = self.written(&folder, &n.name).unwrap_or(n.size);
            Found { entry: Entry { kind: if n.folder { Kind::Folder } else { Kind::File }, name: n.name, size, time: msg::seconds(n.written) }, place, stamp: n.written }
        };
        let open = msg::create(&known(path)?, msg::READS, msg::SHARE_ALL, msg::OPEN, msg::FOLDER);
        if pattern != "*" {
            let a = self.with(open, Vec::from([msg::list(&SAME, pattern, 4096)]), &[NO_FILE, NO_MORE]).await?;
            let Some(a) = a.first().filter(|a| a.status == 0) else { return Ok(Vec::new()) };
            return Ok(self.sense(msg::listed(a))?.into_iter().map(to_found).collect());
        }
        let mut answers = self.all([open, msg::list(&SAME, pattern, NAMES)], &[NO_FILE, NO_MORE]).await?;
        let (Some(mut next), Some(open)) = (answers.pop(), answers.pop()) else { return self.nonsense() };
        let id = self.sense(msg::opened(&open))?.id;
        // Each answer is put in order for itself, and then all of them together.
        let (mut runs, mut count) = (Vec::new(), 0);
        let mut more = Ok(());
        while next.status == 0 {
            // The answer after this one is on its way meanwhile.
            let call = self.call([msg::list(&id, pattern, NAMES)]);
            let mut run: Vec<_> = self.sense(msg::listed(&next))?.into_iter().map(to_found).map(|f| ((f.entry.kind != Kind::Folder, f.entry.name.to_lowercase()), f)).collect();
            run.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            count += run.len();
            if count > MOST_NAMES {
                more = Err(other(format!("more than {MOST_NAMES} names in one folder")).into());
                break;
            }
            runs.push(run.into_iter());
            let Some(answer) = call.answers().await?.pop() else { return self.nonsense() };
            more = self.check(&answer, &[NO_FILE, NO_MORE]);
            if more.is_err() {
                break;
            }
            next = answer;
        }
        self.line.borrow_mut().post(msg::close(&id), self.now.get());
        more?;
        let mut out = Vec::with_capacity(count);
        let mut fronts: Vec<Option<Found>> = Vec::new();
        let mut heap = BinaryHeap::new();
        for (i, run) in runs.iter_mut().enumerate() {
            let first = run.next();
            fronts.push(first.map(|(key, found)| {
                heap.push(Reverse((key, i)));
                found
            }));
        }
        while let Some(Reverse((_, i))) = heap.pop() {
            let next = runs[i].next().map(|(key, found)| {
                heap.push(Reverse((key, i)));
                found
            });
            out.extend(core::mem::replace(&mut fronts[i], next));
            if out.len().is_multiple_of(SORTS) {
                pause().await;
            }
        }
        Ok(out)
    }

    /// One that was just written here gets its name first and is stored then, so nobody has to wait for the server's disk: nothing is lost if that never
    /// happens but this file. False: it isn't one of those.
    async fn rename_new(&self, a: &str, b: &str, to: &str) -> Res<bool> {
        let found = self.opens.borrow().iter().find(|o| o.moves && o.path == a && Rc::strong_count(o) == 1).cloned();
        let Some(open) = found.filter(|_| !to.is_empty()) else { return Ok(false) };
        // It has to be the only one there.
        self.quiet(|o| !core::ptr::eq(o, &*open) && (is_inside(&o.path, a) || is_inside(&o.path, b))).await;
        if let Some(why) = self.trouble(a) {
            return Err(other(why).into());
        }
        self.all([msg::rename(&open.id, to, false)], &[]).await?;
        self.forget(&open);
        // Before it is stored: what goes wrong then is its own.
        self.is_new(b);
        self.put_away(match Rc::try_unwrap(open) {
            Ok(open) => Rc::new(Open { path: b.into(), ..open }),
            Err(open) => open,
        });
        self.room().await;
        Ok(true)
    }

    async fn rename(&self, from: &str, to: &str, over: bool) -> Res<()> {
        let (a, b) = (key(from), key(to));
        if !over && self.rename_new(&a, &b, &there(to)?).await? {
            return Ok(());
        }
        self.quiet(|o| is_inside(&o.path, &a) || is_inside(&o.path, &b)).await;
        if let Some(why) = self.trouble(&a) {
            return Err(other(why).into());
        }
        let (from, to) = (known(from)?, there(to)?);
        if from.is_empty() || to.is_empty() {
            return Err(Fault::ReadOnly.into());
        }
        self.with(msg::create(&from, msg::MOVES, msg::SHARE_ALL, msg::OPEN, if over { msg::NO_FOLDER } else { msg::ANY }), Vec::from([msg::rename(&SAME, &to, over)]), &[]).await?;
        self.is_new(&b);
        Ok(())
    }

    async fn remove(&self, path: &str) -> Res<()> {
        let (name, key) = (known(path)?, key(path));
        if name.is_empty() {
            return Err(Fault::ReadOnly.into());
        }
        // What was written there needn't be stored any more.
        self.opens.borrow().iter().filter(|o| is_inside(&o.path, &key)).for_each(|o| o.dirty.set(false));
        self.quiet(|o| is_inside(&o.path, &key)).await;
        while self.trouble(&key).is_some() {}
        self.with(msg::create(&name, msg::MOVES, msg::SHARE_ALL, msg::OPEN, msg::ANY), Vec::from([msg::remove(&SAME)]), &[]).await?;
        Ok(())
    }

    async fn once(&self, user: u32, request: &Request) -> Res<Done> {
        Ok(match request {
            Request::Ready => Done::Nothing,
            Request::List(path) => Done::List(self.list(path, "*").await?),
            Request::Find(path) => {
                let path = path.trim_matches('/');
                let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
                known(name)?;
                match self.list(folder, name).await {
                    // Something in a file, or in a folder that isn't there.
                    Err(Trouble::Fault(Fault::NotAFolder)) => return Err(Fault::NotFound.into()),
                    list => Done::List(list?.into_iter().take(1).collect()),
                }
            }
            Request::Read(path, from, len) => Done::Data(self.read(user, path, *from, *len).await?),
            Request::Write(path, from, data, patches) => {
                self.write(user, path, *from, data, *patches).await?;
                Done::Nothing
            }
            Request::Settle(path) => {
                self.settle(path).await?;
                Done::Nothing
            }
            Request::MakeFolder(path) => {
                self.with(msg::create(&there(path)?, msg::READS, msg::SHARE_ALL, msg::MAKE, msg::FOLDER), Vec::new(), &[]).await?;
                Done::Nothing
            }
            Request::Remove(path) => {
                self.remove(path).await?;
                Done::Nothing
            }
            Request::Rename(from, to, over) => {
                self.rename(from, to, *over).await?;
                Done::Nothing
            }
            Request::Room => {
                let a = self.with(msg::create("", msg::READS, msg::SHARE_ALL, msg::OPEN, msg::FOLDER), Vec::from([msg::room(&SAME)]), &[]).await?;
                let (all, free) = self.sense(a.first().and_then(msg::rooms))?;
                Done::Room(Room { free, all, about: false })
            }
            Request::Leave => {
                self.quiet(|_| true).await;
                self.all([msg::logoff()], &[]).await?;
                self.line.borrow_mut().kill("signed off");
                Done::Nothing
            }
        })
    }
}

pub async fn run(core: Rc<Core>, user: u32, request: Request) -> Result<Done, Fault> {
    // What was lost isn't found by a new connection.
    if let Request::Settle(path) = &request
        && core.opens.borrow().is_empty()
        && core.closing.borrow().is_empty()
    {
        return core.trouble(&key(path)).map_or(Ok(Done::Nothing), |why| Err(other(why)));
    }
    let mut tries = 0;
    loop {
        core.up().await?;
        match core.once(user, &request).await {
            Ok(done) => return Ok(done),
            Err(Trouble::Fault(why)) => return Err(why),
            Err(Trouble::Lost) => {
                // Until everybody knows.
                while matches!(*core.state.borrow(), State::Up(_)) && core.line.borrow().dead().is_some() {
                    pause().await;
                }
                tries += 1;
                if !request.only_reads() || tries > 2 {
                    let path = match &request {
                        Request::Write(path, ..) | Request::Settle(path) | Request::Remove(path) => key(path),
                        Request::Rename(from, ..) => key(from),
                        _ => String::new(),
                    };
                    // Whoever asked hears it now.
                    core.broken.borrow_mut().retain(|b| b.0 != path);
                    let words = if tries > 2 { "the connection to the server is lost again and again" } else { "the connection to the server was lost" };
                    return Err(other(words));
                }
            }
        }
    }
}
