//! The card's files for `sftp`, `scp` and file managers: version 3 of the protocol, as OpenSSH speaks it
//! (draft-ietf-secsh-filexfer-02). What the device starts from, and its keys, can only be read.

use alloc::{format, string::{String, ToString}, vec, vec::Vec};
use core::task::Poll;
use flyback_home::{Answer, Entry, Fault, Kind, World, places};

/// Bytes of a file in one packet; OpenSSH asks for as much.
const MOST: usize = 32 << 10;
/// A packet: one of the above with its head.
const LONGEST: usize = MOST + 1024;
const MOST_HANDLES: usize = 16;
/// Names in all open folders: one can have more than 60000.
const MOST_NAMES: usize = 70_000;
/// Names in one answer.
const NAMES: usize = 50;
/// The folder in `/` that nobody may change beside Flyback's own: the firmware's.
const CLOSED: &str = "overlays";

const OK: u32 = 0;
const END: u32 = 1;
const NOT_FOUND: u32 = 2;
const DENIED: u32 = 3;
const FAILED: u32 = 4;
const UNKNOWN: u32 = 8;

const WRITE: u32 = 2;
const APPEND: u32 = 4;
const CREATE: u32 = 8;
const EMPTY: u32 = 16;
const NEW: u32 = 32;

enum Handle {
    /// `to`: what it is called in the end, if it is written beside an old one. `own`: nothing in it is older than this handle.
    File { path: String, to: Option<String>, writes: bool, appends: bool, own: bool, size: u64 },
    /// Its path, and what isn't told yet.
    Folder(String, vec::IntoIter<Entry>),
}

enum What {
    Open(String, u32),
    /// There is no such file yet, or it is a new one beside that of the second name.
    Empty(String, Option<String>),
    Folder(String),
    Entry(String),
    Read(String, u64, usize),
    Write(usize, u64, Vec<u8>),
    Remove { path: String, folder: bool, seen: bool },
    MakeFolder(String),
    Rename { from: String, to: String, over: bool, clash: bool },
    /// The PC may believe that this is stored, and is what the second name says.
    Close { path: String, to: Option<String>, step: Step },
}

/// Of closing a file.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Store,
    Replace,
    /// After the old one made way.
    StoreAgain,
    /// That failed: the new one goes.
    GiveUp,
}

/// One connection's.
#[derive(Default)]
pub struct Files {
    /// What came, and how much of it is done with.
    input: Vec<u8>,
    used: usize,
    /// Number of the request, and what it wants.
    job: Option<(u32, What)>,
    /// The world was asked for it.
    begun: bool,
    handles: [Option<Handle>; MOST_HANDLES],
}

/// Fields of a packet.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (now, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(now)
    }

    fn number(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.bytes(4)?.try_into().ok()?))
    }

    fn long(&mut self) -> Option<u64> {
        Some(u64::from_be_bytes(self.bytes(8)?.try_into().ok()?))
    }

    fn string(&mut self) -> Option<&'a [u8]> {
        let n = self.number()?;
        self.bytes(n as usize)
    }

    /// As one from the root, without `.` and `..`.
    fn path(&mut self) -> Option<String> {
        let text = core::str::from_utf8(self.string()?).ok()?;
        let mut parts: Vec<&str> = Vec::new();
        for part in text.split('/') {
            match part {
                "" | "." => (),
                ".." => drop(parts.pop()),
                part => parts.push(part),
            }
        }
        Some(format!("/{}", parts.join("/")))
    }

    fn handle(&mut self) -> Option<usize> {
        Some(u32::from_be_bytes(self.string()?.try_into().ok()?) as usize)
    }
}

pub struct Reply(Vec<u8>);

impl Reply {
    pub fn new(kind: u8, id: u32) -> Self {
        Self([&[0, 0, 0, 0, kind][..], &id.to_be_bytes()].concat())
    }

    pub fn number(mut self, n: u32) -> Self {
        self.0.extend(n.to_be_bytes());
        self
    }

    pub fn long(mut self, n: u64) -> Self {
        self.0.extend(n.to_be_bytes());
        self
    }

    pub fn string(self, bytes: &[u8]) -> Self {
        let mut all = self.number(bytes.len() as u32);
        all.0.extend(bytes);
        all
    }

    fn entry(self, path: &str, e: &Entry) -> Self {
        // Size, rights, times.
        let time = e.time as u32;
        self.number(1 | 4 | 8).long(e.size).number(mode(path, e)).number(time).number(time)
    }

    pub fn done(mut self) -> Vec<u8> {
        let n = self.0.len() as u32 - 4;
        self.0[..4].copy_from_slice(&n.to_be_bytes());
        self.0
    }
}

fn status(id: u32, code: u32, words: &str) -> Vec<u8> {
    Reply::new(101, id).number(code).string(words.as_bytes()).string(b"en").done()
}

fn fault(id: u32, why: &Fault) -> Vec<u8> {
    let code = match why {
        Fault::NotFound => NOT_FOUND,
        Fault::ReadOnly => DENIED,
        _ => FAILED,
    };
    status(id, code, &why.to_string())
}

fn answer(id: u32, done: Result<(), Fault>) -> Vec<u8> {
    done.map_or_else(|why| fault(id, &why), |()| status(id, OK, "done"))
}

/// Whether anything may be changed there. Files in `/` itself are those that the device starts from.
fn is_open(path: &str, folder: bool) -> bool {
    let mut parts = path.split('/').filter(|p| !p.is_empty()).map(|p| p.trim_end_matches(['.', ' ']));
    let Some(first) = parts.next() else { return false };
    !places::is_ours(path) && !CLOSED.eq_ignore_ascii_case(first) && (folder || parts.next().is_some())
}

fn is_folder(e: &Entry) -> bool {
    e.kind == Kind::Folder
}

fn mode(path: &str, e: &Entry) -> u32 {
    let kind = if is_folder(e) { 0o040_555 } else { 0o100_444 };
    if is_open(path, is_folder(e)) { kind | 0o200 } else { kind }
}

fn inside(folder: &str, name: &str) -> String {
    format!("{}/{name}", folder.trim_end_matches('/'))
}

fn root() -> Entry {
    Entry { name: "/".into(), kind: Kind::Folder, size: 0, time: 0 }
}

fn entry(world: &mut dyn World, path: &str) -> Answer<Entry> {
    if path == "/" { Poll::Ready(Ok(root())) } else { world.entry(path) }
}

impl Files {
    /// Room for what the PC sends: the rest waits in the network.
    pub fn wants_more(&self) -> bool {
        self.input.len() - self.used < LONGEST
    }

    pub fn feed(&mut self, bytes: Vec<u8>) {
        if self.used == self.input.len() {
            self.input = bytes;
        } else {
            self.input.drain(..self.used);
            self.input.extend(bytes);
        }
        self.used = 0;
    }

    /// Length of the next request, once its head is there.
    fn next(&self) -> Option<usize> {
        self.input[self.used..].first_chunk().map(|head| u32::from_be_bytes(*head) as usize)
    }

    /// The next request is whole.
    pub fn is_ready(&self) -> bool {
        self.next().is_some_and(|n| self.input.len() - self.used >= n.saturating_add(4))
    }

    /// Asked the world something, and has to ask the same again.
    pub fn is_asking(&self) -> bool {
        self.begun
    }

    /// The path that the world is to be asked for next.
    pub fn wants(&self) -> Option<String> {
        Some(match &self.job.as_ref()?.1 {
            // What is in it counts: that may come from somewhere else.
            What::Folder(path) => inside(path, "*"),
            What::Write(i, ..) => match self.handles.get(*i) {
                Some(Some(Handle::File { path, .. })) => path.clone(),
                _ => "/".into(),
            },
            What::Open(path, _) | What::Empty(path, _) | What::Entry(path) | What::Read(path, ..) | What::MakeFolder(path) => path.clone(),
            What::Remove { path, .. } | What::Close { path, .. } | What::Rename { from: path, .. } => path.clone(),
        })
    }

    /// Asks the world for that. `None`: it needs time, and has to be asked again.
    pub fn ask(&mut self, world: &mut dyn World) -> Option<Vec<u8>> {
        let (id, what) = self.job.take()?;
        self.go_on(id, what, world)
    }

    /// Reads the next request, if the last one has its answer. That is all if the world needn't be asked: then this is the answer.
    /// `Err`: the PC doesn't speak the protocol.
    pub fn read(&mut self) -> Result<Option<Vec<u8>>, ()> {
        if self.job.is_some() {
            return Ok(None);
        }
        let Some(n) = self.next() else { return Ok(None) };
        if n == 0 || n > LONGEST {
            return Err(());
        }
        if !self.is_ready() {
            return Ok(None);
        }
        let input = core::mem::take(&mut self.input);
        let from = self.used + 4;
        let answer = self.answer(&input[from..from + n]);
        (self.input, self.used) = (input, from + n);
        answer
    }

    fn answer(&mut self, packet: &[u8]) -> Result<Option<Vec<u8>>, ()> {
        let mut f = Fields(&packet[1..]);
        if packet[0] == 1 {
            // The version, then what else there is.
            return Ok(Some(Reply::new(2, 3).string(b"posix-rename@openssh.com").string(b"1").string(b"limits@openssh.com").string(b"1").done()));
        }
        let id = f.number().ok_or(())?;
        match self.request(packet[0], id, &mut f).ok_or(())? {
            Ok(what) => {
                self.job = Some((id, what));
                Ok(None)
            }
            Err(reply) => Ok(Some(reply)),
        }
    }

    /// What a request wants of the world, or the answer if it takes none. `None`: it isn't whole.
    fn request(&mut self, kind: u8, id: u32, f: &mut Fields) -> Option<Result<What, Vec<u8>>> {
        let denied = || Err(fault(id, &Fault::ReadOnly));
        let gone = || Err(status(id, FAILED, "no such handle"));
        Some(match kind {
            // Open, close, read, write.
            3 => {
                let (path, flags) = (f.path()?, f.number()?);
                if flags & WRITE != 0 && !is_open(&path, false) { denied() } else { Ok(What::Open(path, flags)) }
            }
            4 => {
                let i = f.handle()?;
                match self.handles.get_mut(i).and_then(Option::take) {
                    Some(Handle::File { path, to, writes: true, .. }) => Ok(What::Close { path, to, step: Step::Store }),
                    Some(_) => Err(status(id, OK, "done")),
                    None => gone(),
                }
            }
            5 => {
                let (i, from, n) = (f.handle()?, f.long()?, f.number()?);
                match self.handles.get(i) {
                    Some(Some(Handle::File { path, .. })) => Ok(What::Read(path.clone(), from, MOST.min(n as usize))),
                    _ => gone(),
                }
            }
            6 => {
                let (i, from, data) = (f.handle()?, f.long()?, f.string()?);
                match self.handles.get(i) {
                    Some(Some(Handle::File { writes: true, appends, size, .. })) => {
                        let from = if *appends { *size } else { from };
                        // `scp` opens an old file as it is and writes it from the beginning: a new one, as with every other writing here.
                        if from == *size || from == 0 { Ok(What::Write(i, from, data.into())) } else { Err(status(id, FAILED, "a file can only be written from its beginning to its end")) }
                    }
                    Some(Some(_)) => denied(),
                    _ => gone(),
                }
            }
            7 | 17 => Ok(What::Entry(f.path()?)),
            8 => match self.handles.get(f.handle()?) {
                Some(Some(Handle::File { path, .. })) => Ok(What::Entry(path.clone())),
                Some(Some(Handle::Folder(..))) => Err(Reply::new(105, id).entry("/", &root()).done()),
                _ => gone(),
            },
            // Rights and times are not kept: programs ask for it after every copy.
            9 | 10 => Err(status(id, OK, "done")),
            11 => Ok(What::Folder(f.path()?)),
            12 => match self.handles.get_mut(f.handle()?) {
                Some(Some(Handle::Folder(_, list))) if list.as_slice().is_empty() => Err(status(id, END, "that's all")),
                Some(Some(Handle::Folder(path, list))) => {
                    let some: Vec<Entry> = list.take(NAMES).collect();
                    let reply = Reply::new(104, id).number(some.len() as u32);
                    Err(some.iter().fold(reply, |reply, e| {
                        let (name, whole) = (&e.name, inside(path, &e.name));
                        let long = format!("{}r{}-r--r-- 1 flyback flyback {:>10} {name}", if is_folder(e) { 'd' } else { '-' }, if mode(&whole, e) & 0o200 != 0 { 'w' } else { '-' }, e.size);
                        reply.string(name.as_bytes()).string(long.as_bytes()).entry(&whole, e)
                    }).done())
                }
                _ => gone(),
            },
            13 | 15 => {
                let (path, folder) = (f.path()?, kind == 15);
                if is_open(&path, folder) { Ok(What::Remove { path, folder, seen: false }) } else { denied() }
            }
            14 => {
                let path = f.path()?;
                if is_open(&path, true) { Ok(What::MakeFolder(path)) } else { denied() }
            }
            16 => {
                let path = f.path()?;
                Err(Reply::new(104, id).number(1).string(path.as_bytes()).string(path.as_bytes()).number(0).done())
            }
            18 => Self::rename(id, f.path()?, f.path()?, false),
            200 => match f.string()? {
                b"posix-rename@openssh.com" => Self::rename(id, f.path()?, f.path()?, true),
                b"limits@openssh.com" => Err(Reply::new(201, id).long(LONGEST as u64).long(MOST as u64).long(MOST as u64).long(MOST_HANDLES as u64).done()),
                _ => Err(status(id, UNKNOWN, "not here")),
            },
            _ => Err(status(id, UNKNOWN, "not here")),
        })
    }

    /// Whether they are folders isn't known yet: a file to or from `/` is refused later.
    fn rename(id: u32, from: String, to: String, over: bool) -> Result<What, Vec<u8>> {
        if is_open(&from, true) && is_open(&to, true) { Ok(What::Rename { from, to, over, clash: false }) } else { Err(fault(id, &Fault::ReadOnly)) }
    }

    /// Where a new one is written while this one stays. `None`: it takes everything at once by itself, or can't have anything beside it.
    fn beside(&self, path: &str, there: &Entry, world: &dyn World) -> Option<String> {
        let guests = world.guest().is_some_and(|g| path.strip_prefix(g.folder.as_str()).is_some_and(|rest| rest.starts_with('/')));
        if guests || matches!(there.kind, Kind::Folder | Kind::Value) {
            return None;
        }
        let (folder, name) = path.rsplit_once('/')?;
        let stem: String = name.chars().take(100).collect();
        let is_taken = |new: &String| self.handles.iter().flatten().any(|h| matches!(h, Handle::File { path, .. } if path == new));
        (0..=MOST_HANDLES).map(|n| format!("{folder}/{stem}.sent{}~", if n > 0 { n.to_string() } else { String::new() })).find(|new| !is_taken(new))
    }

    /// The PC is gone: what it hadn't finished beside an old file, for whoever clears up.
    pub fn litter(&mut self) -> Vec<String> {
        let mut all: Vec<String> = self.handles.iter_mut().filter_map(Option::take).filter_map(|h| match h {
            Handle::File { path, to: Some(_), .. } => Some(path),
            _ => None,
        }).collect();
        match self.job.take() {
            Some((_, What::Empty(path, Some(_)))) => all.push(path),
            // Not if it has its name already.
            Some((_, What::Close { path, to: Some(_), step })) if step != Step::StoreAgain => all.push(path),
            _ => {}
        }
        all
    }

    fn keep(&mut self, id: u32, handle: Handle) -> Vec<u8> {
        match self.handles.iter().position(Option::is_none) {
            Some(i) => {
                self.handles[i] = Some(handle);
                Reply::new(102, id).string(&(i as u32).to_be_bytes()).done()
            }
            None => status(id, FAILED, "too many open files"),
        }
    }

    /// Asks the world; what has no answer yet stays for the next turn.
    fn go_on(&mut self, id: u32, mut what: What, world: &mut dyn World) -> Option<Vec<u8>> {
        loop {
            match self.question(id, &mut what, world) {
                Poll::Pending => {
                    (self.job, self.begun) = (Some((id, what)), true);
                    return None;
                }
                Poll::Ready(Ok(reply)) => {
                    self.begun = false;
                    return Some(reply);
                }
                Poll::Ready(Err(next)) => what = next,
            }
        }
    }

    /// The reply, or what to ask next.
    fn question(&mut self, id: u32, what: &mut What, world: &mut dyn World) -> Poll<Result<Vec<u8>, What>> {
        let ready = |reply| Poll::Ready(Ok(reply));
        macro_rules! ask {
            ($question:expr) => {
                match $question {
                    Poll::Pending => return Poll::Pending,
                    Poll::Ready(done) => done,
                }
            };
        }
        match what {
            What::Open(path, flags) => {
                let (writes, appends) = (*flags & WRITE != 0, *flags & APPEND != 0);
                match ask!(entry(world, path)) {
                    Ok(e) if is_folder(&e) => ready(fault(id, &Fault::IsAFolder)),
                    Ok(_) if writes && *flags & NEW != 0 => ready(fault(id, &Fault::Exists)),
                    Ok(e) if writes && *flags & EMPTY != 0 => Poll::Ready(Err(match self.beside(path, &e, world) {
                        Some(new) => What::Empty(new, Some(core::mem::take(path))),
                        None => What::Empty(core::mem::take(path), None),
                    })),
                    Ok(e) => ready(self.keep(id, Handle::File { path: core::mem::take(path), to: None, writes, appends, own: false, size: e.size })),
                    Err(Fault::NotFound) if writes && *flags & CREATE != 0 => Poll::Ready(Err(What::Empty(core::mem::take(path), None))),
                    Err(why) => ready(fault(id, &why)),
                }
            }
            What::Empty(path, to) => match ask!(world.write(path, 0, &[])) {
                Ok(()) => ready(self.keep(id, Handle::File { path: core::mem::take(path), to: to.take(), writes: true, appends: false, own: true, size: 0 })),
                Err(why) => ready(fault(id, &why)),
            },
            What::Folder(path) => match ask!(world.list(path)) {
                Ok(list) => {
                    let open = self.handles.iter().flatten().map(|h| if let Handle::Folder(_, list) = h { list.len() } else { 0 });
                    if open.sum::<usize>() + list.len() > MOST_NAMES {
                        return ready(status(id, FAILED, "too many names in open folders"));
                    }
                    ready(self.keep(id, Handle::Folder(core::mem::take(path), list.into_iter())))
                }
                Err(why) => ready(fault(id, &why)),
            },
            What::Entry(path) => match ask!(entry(world, path)) {
                Ok(e) => ready(Reply::new(105, id).entry(path, &e).done()),
                Err(why) => ready(fault(id, &why)),
            },
            What::Read(path, from, n) => {
                let mut data = vec![0; *n];
                match ask!(world.read(path, *from, &mut data)) {
                    Ok(0) => ready(status(id, END, "that's all")),
                    Ok(n) => ready(Reply::new(103, id).string(&data[..n]).done()),
                    Err(why) => ready(fault(id, &why)),
                }
            }
            What::Write(i, from, data) => {
                if let Some(Some(Handle::File { path, to: None, own: false, size: 1.., .. })) = self.handles.get(*i)
                    && *from == 0
                {
                    // All of the old one makes way, but not before the new one is whole.
                    let old = path.clone();
                    let new = match ask!(entry(world, &old)) {
                        Ok(e) => self.beside(&old, &e, world),
                        Err(why) => return ready(fault(id, &why)),
                    };
                    if let Some(Some(Handle::File { path, to, own, .. })) = self.handles.get_mut(*i) {
                        *own = true;
                        if let Some(new) = new {
                            (*path, *to) = (new, Some(old));
                        }
                    }
                }
                let Some(Some(Handle::File { path, size, .. })) = self.handles.get_mut(*i) else { return ready(status(id, FAILED, "no such handle")) };
                let done = ask!(world.write(path, *from, data));
                if done.is_ok() {
                    *size = *from + data.len() as u64;
                }
                ready(answer(id, done))
            }
            What::Close { path, to, step } => loop {
                let done = match (*step, &*to) {
                    (Step::Store, _) => ask!(world.settle(path)),
                    (Step::Replace, Some(to)) => ask!(world.replace(path, to)),
                    (Step::StoreAgain, Some(to)) => ask!(world.settle(to)),
                    (Step::GiveUp, _) => {
                        let _ = ask!(world.remove(path));
                        return ready(status(id, FAILED, "not written, the old one is still there"));
                    }
                    (_, None) => Ok(()),
                };
                *step = match (*step, done) {
                    (Step::Store, Ok(())) if to.is_some() => Step::Replace,
                    (Step::Replace, Ok(())) => Step::StoreAgain,
                    (Step::Store | Step::Replace, Err(_)) if to.is_some() => Step::GiveUp,
                    (_, done) => return ready(answer(id, done)),
                };
            },
            What::Remove { path, folder, seen } => {
                if !*seen {
                    match ask!(world.entry(path)) {
                        Ok(e) if is_folder(&e) == *folder => *seen = true,
                        Ok(_) => return ready(fault(id, if *folder { &Fault::NotAFolder } else { &Fault::IsAFolder })),
                        Err(why) => return ready(fault(id, &why)),
                    }
                }
                ready(answer(id, ask!(world.remove(path))))
            }
            What::MakeFolder(path) => ready(answer(id, ask!(world.make_folder(path)))),
            What::Rename { from, to, over, clash } => {
                if !is_open(from, false) || !is_open(to, false) {
                    // In `/` only folders have another name.
                    match ask!(world.entry(from)) {
                        Ok(e) if !is_folder(&e) => return ready(fault(id, &Fault::ReadOnly)),
                        Ok(_) => (),
                        Err(why) => return ready(fault(id, &why)),
                    }
                }
                if !*clash {
                    match ask!(world.rename(from, to)) {
                        Err(Fault::Exists) if *over => *clash = true,
                        done => return ready(answer(id, done)),
                    }
                }
                ready(answer(id, ask!(world.replace(from, to))))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Files {
        fn turn(&mut self, world: &mut dyn World) -> Result<Option<Vec<u8>>, ()> {
            Ok(self.read()?.or_else(|| self.ask(world)))
        }
    }

    /// Whoever opens the largest folder again and again gets it once.
    #[test]
    fn large_folders() {
        let mut world = crate::common::Fake::empty();
        world.put("/many", Kind::Folder, b"");
        (0..60_000).for_each(|i| world.put(&format!("/many/{i}"), Kind::File, b""));
        let mut files = Files::default();
        let mut ask = |kind: u8, text: &[u8]| {
            files.feed(Reply::new(kind, 7).string(text).done());
            loop {
                if let Some(reply) = files.turn(&mut world).unwrap() {
                    return reply;
                }
            }
        };
        let first = ask(11, b"/many");
        assert_eq!((first[4], ask(11, b"/many")[4]), (102, 101));
        // Part of it is told: names without the path, and rights.
        let some = ask(12, &first[13..]);
        assert_eq!((some[4], &some[9..13], &some[17..18]), (104, &50u32.to_be_bytes()[..], &b"0"[..]));
        assert_eq!(ask(4, &first[13..])[12], 0);
        assert_eq!(ask(11, b"/many")[4], 102);
    }

    fn ask(files: &mut Files, world: &mut crate::common::Fake, packet: Reply) -> Vec<u8> {
        files.feed(packet.done());
        (0..1000).find_map(|_| files.turn(world).unwrap()).expect("an answer")
    }

    /// With and without the wish to empty it first: both kinds of `scp` do that.
    #[test]
    fn an_old_file_stays_until_the_new_one_is_whole() {
        for flags in [WRITE | CREATE | EMPTY, WRITE | CREATE] {
            let mut world = crate::common::Fake::empty();
            world.put("/games", Kind::Folder, b"");
            world.put("/games/a.d64", Kind::Game, b"all of the old");
            let names = |world: &crate::common::Fake| world.nodes.keys().cloned().collect::<Vec<_>>();
            let before = names(&world);
            let read = |world: &crate::common::Fake| world.nodes["/games/a.d64"].data.clone();
            let mut files = Files::default();
            let open = || Reply::new(3, 1).string(b"/games/a.d64").number(flags).number(0);
            let write = |handle: &[u8], from: u64| Reply::new(6, 2).string(handle).long(from).string(b"new");
            // The PC goes away in the middle, or in the middle of a question.
            for turns in [0, 1] {
                let handle = ask(&mut files, &mut world, open())[13..].to_vec();
                assert_eq!(ask(&mut files, &mut world, write(&handle, 0))[12], 0);
                assert_eq!(read(&world), b"all of the old");
                if turns > 0 {
                    files.feed(Reply::new(4, 3).string(&handle).done());
                    let _ = files.turn(&mut world).unwrap();
                }
                for path in files.litter() {
                    while world.remove(&path).is_pending() {}
                }
                files = Files::default();
                assert_eq!((names(&world), read(&world)), (before.clone(), b"all of the old".to_vec()));
            }
            let handle = ask(&mut files, &mut world, open())[13..].to_vec();
            for from in [0, 3] {
                assert_eq!(ask(&mut files, &mut world, write(&handle, from))[12], 0);
            }
            assert_eq!(read(&world), b"all of the old");
            assert_eq!(ask(&mut files, &mut world, Reply::new(4, 3).string(&handle))[12], 0);
            assert_eq!((names(&world), read(&world)), (before, b"newnew".to_vec()));
            // Behind its end it is still the same file.
            let handle = ask(&mut files, &mut world, Reply::new(3, 1).string(b"/games/a.d64").number(WRITE).number(0))[13..].to_vec();
            assert_eq!(ask(&mut files, &mut world, write(&handle, 6))[12], 0);
            assert_eq!(read(&world), b"newnewnew");
        }
    }

    #[test]
    fn what_may_be_changed() {
        for (path, folder, open) in [
            ("/", true, false), ("/config.txt", false, false), ("/new.txt", false, false), ("/games", true, true), ("/games/a.d64", false, true), ("/ssh", true, false), ("/SSH/authorized_keys", false, false), ("/ssh./x", false, false),
            ("/Overlays/x", false, false), ("/system", true, false), ("/System/ssh/authorized_keys", false, false), ("/system/new", true, false), ("/system/firmware/BCM4345C0.hcd", false, true), ("/sshx/y", false, true),
        ] {
            assert_eq!(is_open(path, folder), open, "{path}");
        }
        let path = |text: &str| Fields(&Reply(vec![]).string(text.as_bytes()).0).path().unwrap();
        for (text, whole) in [(".", "/"), ("", "/"), ("games/../ssh/./host", "/ssh/host"), ("/../../a", "/a"), ("/a//b/", "/a/b")] {
            assert_eq!(path(text), whole);
        }
    }
}
