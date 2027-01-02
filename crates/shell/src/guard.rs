//! What lines that somebody else has thought of may really do, looked at where it is done: at each call of the `World`. `deed` judges by the words of a line before it
//! runs; here nobody knows that line, or trusts what was said of it. Whoever runs for Stan without a person's yes has a [`Guard`] in its `Ctx`, and with it all that it
//! starts: scripts, programs, and commands that aren't in the kernel.

use crate::{commands, deed, errand, path, safe, work::Port};
use alloc::{boxed::Box, collections::BTreeMap, format, rc::Rc, string::String, sync::Arc, vec::Vec};
use core::{cell::{Cell, RefCell}, task::{Poll::{self, Ready}, ready}};
use flyback_home::{
    Answer, BlockDeed, Board, Choice, Device, Disks, Door, Entry, Event, Fault, Format, Geometry, Growth, Guest, Kind, LineId, Link, Make, Media, Menus, Mount, Mounted, Net, News, Open, Pad, Picture, Platter, Playing, Reply, Room, Seek, Setting,
    SocketAddrV4, Stage, Task, Tune, Voice, Volume, Way, Where, Wish, World, Zone, places,
    process::{self, Begin},
};

pub const LOOKS: &str = "this does more than look. Write it as a command for the person, behind a $";
const KEPT: &str = "Flyback keeps that or starts it by itself, and nobody was asked. A line with this very path as its last word asks the person";
const THERE: &str = "is there already, and nobody was asked. A line with this very path as its last word asks the person";
const GONE: &str = "would be gone, and nobody was asked. rm asks the person";
const LOST: &str = "would be gone when the power goes off, and nobody was asked. Copy it, or name the folder in /tmp in the line";
const OUT: &str = "that takes something out of this device after a text that isn't the person's, and nobody was asked. A line with this very path as its last word asks them";
const KEY: &str = "a key or a password would be in there, under a name that doesn't say so. Only the person does that";
const SECRET: &str = "nobody gets to hear what is in there";
const PLANT: &str = "the person may start that, or Flyback goes by what is in it, and nobody was asked. A line with this very path as its last word asks the person";
const NAME: &str = "that name means something else until now, and nobody was asked. Take another one, or a line with this very path as its last word asks the person";
const DISK: &str = "that changes or copies a whole disk or its image, and nobody was asked. A line with part and the disk as it is called, in no variable, script or loop, asks the person";
const DRIVE: &str = "that writes or erases the disk in the drive, and nobody was asked. A line with floppy write or floppy erase, in no variable, script or loop, asks the person";
pub const WAS_KEY: &str = "a key or a password was read before, and may be in there. Only the person does that";
const OTHER: &str = "that is another name of a file that is there, and nobody was asked. Write the name as ls says it";
pub const DOOR: &str = "nobody was asked about that, and it is as it was. Only the person changes who may come in, who answers and what this device is called";
const TOLD: &str = "the person has said yes, but wasn't told of that one. Write it as a line of its own, with this very path";
const MORE: &str = "nobody was asked about that. Write it as a line of its own";

#[derive(Default)]
struct Asked {
    call: String,
    /// Only a few.
    entries: Vec<(String, Result<Entry, Fault>)>,
    starts: Vec<(String, Result<Vec<u8>, Fault>)>,
}

#[derive(Default)]
pub struct Guard {
    /// Nothing at all changes. Else what destroys nothing is done.
    looks: bool,
    /// A person has said yes to the line: then it does all that it likes, but what starts by itself, or harms once something is typed, only where they were told of it.
    sure: bool,
    /// What they were told of, and whether with all that is in it.
    told: RefCell<Vec<(String, bool)>>,
    /// Somebody else's words may have led here: nothing leaves the device.
    foreign: bool,
    /// `Port::places`, `Port::vacant`
    places: Vec<String>,
    vacant: Rc<RefCell<Vec<String>>>,
    /// The names of all games and apps, once somebody wants to know them.
    games: RefCell<Option<Hunt>>,
    /// What it has asked on the way to this one call. A question to the `World` is asked until it has its answer, and then not again.
    asked: RefCell<Asked>,
    /// Whose the files and folders are that it has touched, by what they are called on any disk.
    known: RefCell<BTreeMap<String, Vec<Mark>>>,
    /// What was copied, and may go now.
    given: RefCell<Vec<String>>,
    /// The question to which a person has said yes, and whether that was for all that follow.
    yes: RefCell<String>,
    all: Cell<bool>,
    /// Something was refused.
    pub broke: Cell<bool>,
    /// A key or a password was read: what the line says isn't for him.
    pub heard: Cell<bool>,
    /// Something at the door was to change, and didn't.
    pub shut: Cell<bool>,
    /// The same as `heard`, but not for what is only copied. From then on it may be in all that is written, whatever is read behind it.
    has_key: Cell<bool>,
    /// The line to the drives.
    cable: Cell<Option<LineId>>,
}

/// Of a file or a folder, and not of its name: it goes where that goes.
#[derive(Clone)]
struct Mark {
    path: String,
    /// Made by this line. Else it was there, and is where this line has put it, or gets more lines from it.
    mine: bool,
    /// It was looked at, and may get more behind its end.
    open: bool,
}

/// One file that is copied as it is, and the path that it gets: whoever has this reads nothing else, and writes nothing else.
pub type Copies = Rc<(String, String)>;

fn key(path: &str) -> String {
    path.to_lowercase()
}

/// The same from the root of its disk on: where two of these are the same it may be one file.
pub fn bare(path: &str) -> String {
    crate::program::seen_from(path).last().unwrap_or_default().to_lowercase()
}

/// Whether this name may mean a file that is called otherwise: a card has short ones like LONGNA~1.TXT, and some disks don't count a dot at the end. Only a look at the
/// folder tells.
pub fn is_odd(name: &str) -> bool {
    let end = name.rfind('~').map(|at| name[at + 1..].split('.').next().unwrap_or_default());
    name.ends_with(['.', ' ']) || end.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn overlaps(a: &str, b: &str) -> bool {
    path::inside(a, b).is_some() || path::inside(b, a).is_some()
}

/// What a file will be called once it is whole.
pub fn finished(path: &str) -> &str {
    path.rfind(".new").filter(|_| safe::is_new(path::name(path))).map_or(path, |at| &path[..at])
}

/// Names of more files nobody keeps: then it asks once too often.
const MOST: usize = 50_000;

impl Guard {
    /// A key may be in all that the line does now.
    pub fn has_key(&self) -> bool {
        self.has_key.get()
    }

    pub fn looks() -> Self {
        Self { looks: true, ..Self::default() }
    }

    /// What was read before may have been written by somebody else.
    pub fn works(port: &Port) -> Self {
        Self { foreign: port.foreign, places: port.places.clone(), vacant: port.vacant.clone(), ..Self::default() }
    }

    pub fn after_yes(port: &Port) -> Self {
        Self { sure: true, foreign: false, ..Self::works(port) }
    }

    pub fn is_sure(&self) -> bool {
        self.sure
    }

    pub fn tells(&self, path: &str, deep: bool) {
        self.told.borrow_mut().push((key(&places::plain(path)), deep));
    }

    fn was_told(&self, path: &str) -> bool {
        let path = key(&places::plain(path));
        self.told.borrow().iter().any(|(t, deep)| *t == path || *deep && path::inside(&path, t).is_some())
    }

    /// Whether the person who has said yes knows that something comes there. `start`: the first bytes of a file.
    pub fn surely(&self, world: &mut dyn World, path: &str, start: Option<&[u8]>) -> Answer<()> {
        let path = finished(path);
        let is_untold = |p: &str| (deed::is_kept(p) || deed::is_list(p)) && !self.was_told(p);
        if is_untold(path) {
            return Ready(self.no(TOLD));
        }
        if self.was_told(path) || start.is_none() && !is_odd(path::name(path)) {
            return Ready(Ok(()));
        }
        match ready!(self.entry(world, path)) {
            Ok(there) if is_untold(&path::join(path::parent(path), &there.name)) => Ready(self.no(TOLD)),
            Err(Fault::NotFound) => start.map_or(Ready(Ok(())), |start| self.plants(world, path, start)),
            // The call itself says what is wrong.
            _ => Ready(Ok(())),
        }
    }

    /// Before the line runs: a file of which only the path is known.
    pub fn checks(&self, world: &mut dyn World, path: &str) -> Answer<()> {
        self.call(format!("check {path}"), || self.surely(world, path, Some(&[])))
    }

    /// The same for what gets another path as a whole.
    fn surely_goes(&self, world: &mut dyn World, from: &str, to: &str) -> Answer<()> {
        if bare(from) == bare(to) {
            return Ready(Ok(()));
        }
        let mut start = [0; 4];
        let n = match ready!(self.entry(world, from)) {
            Ok(e) if !matches!(e.kind, Kind::Folder | Kind::Value) => Some(ready!(self.start(world, from, &mut start)).unwrap_or(0).min(4)),
            _ => None,
        };
        self.surely(world, to, n.map(|n| &start[..n]))
    }

    pub fn only_looks(&self) -> bool {
        self.looks
    }

    /// A person has answered a question of a command.
    pub fn answered(&self, question: &str, button: &str) {
        let is_all = matches!(button, "All" | "Newer");
        self.all.set(self.all.get() || is_all);
        *self.yes.borrow_mut() = if is_all || button == "Replace" { question.into() } else { String::new() };
    }

    /// The next command begins: a yes was for the one before it.
    pub fn next(&self) {
        self.all.set(false);
        self.yes.borrow_mut().clear();
    }

    /// It is somewhere else now, and was looked at there. That one is the only one then.
    pub fn gives(&self, path: &str, to: &str) -> Result<(), Fault> {
        if self.sure {
            return Ok(());
        }
        self.leaves(path)?;
        self.stays(path, to)?;
        if !self.is_all_mine(path) {
            let all = self.under(to);
            self.forget(to);
            all.into_iter().filter(|m| path::inside(&m.path, &key(to)).is_some()).for_each(|m| self.marks(&m.path, false));
            self.marks(to, false);
        }
        self.given.borrow_mut().push(key(path));
        Ok(())
    }

    fn no<T>(&self, why: &str) -> Result<T, Fault> {
        self.broke.set(true);
        Err(Fault::Other(if self.looks { LOOKS } else if self.sure { TOLD } else { why }.into()))
    }

    fn may(&self) -> Result<(), Fault> {
        if self.looks { self.no(LOOKS) } else { Ok(()) }
    }

    /// Whole disks: what is on them is the person's, and there may be keys among it, which no name tells.
    /// After a yes the program's own question comes, and the name of the disk that is typed.
    pub fn disks(&self) -> Result<(), Fault> {
        if self.sure { Ok(()) } else { self.no(DISK) }
    }

    /// Whether the inside of this file, the image of a disk, may be changed: only if it was made by whoever wants that.
    pub fn patches(&self, path: &str) -> Result<(), Fault> {
        self.may()?;
        if !self.sure && self.is_new(path) { self.keeps_key(path, None) } else { self.disks() }
    }

    /// What `floppy` is there for this time. It asks by itself before it writes, but only a line that the person knows gets so far.
    pub fn floppy(&self, verb: &str) -> Result<(), Fault> {
        match &*verb.to_ascii_lowercase() {
            "info" | "rpm" => Ok(()),
            "write" | "erase" if !self.sure => self.no(DRIVE),
            _ => self.may(),
        }
    }

    fn mark(&self, path: &str) -> Option<Mark> {
        let path = key(path);
        self.known.borrow().get(&bare(&path))?.iter().find(|m| m.path == path).cloned()
    }

    fn is_new(&self, path: &str) -> bool {
        self.mark(path).is_some_and(|m| m.mine)
    }

    /// Nor is something in there that this line has only brought there.
    fn is_all_mine(&self, path: &str) -> bool {
        self.is_new(path) && self.under(path).iter().all(|m| m.mine)
    }

    /// All that is known of it and of what is in it, whatever disk that is on.
    fn under(&self, path: &str) -> Vec<Mark> {
        let (known, bare) = (self.known.borrow(), bare(path));
        // 0 comes behind /.
        let inside = known.range(format!("{bare}/")..format!("{bare}0")).flat_map(|m| m.1);
        known.get(&bare).into_iter().flatten().chain(inside).cloned().collect()
    }

    fn forget(&self, path: &str) {
        let all = self.under(path);
        let mut known = self.known.borrow_mut();
        for mark in all {
            known.remove(&bare(&mark.path));
        }
    }

    fn marks(&self, path: &str, mine: bool) {
        self.puts(Mark { path: key(path), mine, open: false });
    }

    fn puts(&self, mark: Mark) {
        let mut known = self.known.borrow_mut();
        if known.len() >= MOST {
            known.clear();
        }
        let all = known.entry(bare(&mark.path)).or_default();
        all.retain(|m| m.path != mark.path);
        all.push(mark);
    }

    /// Something is there now that wasn't before: what was known of this path is of something else, and what was copied from there isn't all any more.
    fn arrives(&self, path: &str) {
        let bare = bare(path);
        self.given.borrow_mut().retain(|g| !overlaps(&self::bare(g), &bare));
    }

    /// It has another path now, with all that is in it.
    fn moved(&self, from: &str, to: &str) {
        let (old, new) = (key(from), key(to));
        let is_mine = self.is_new(from);
        let all: Vec<Mark> = self.under(from).into_iter().filter(|m| m.path != old && path::inside(&m.path, &old).is_some()).collect();
        self.forget(from);
        self.forget(to);
        self.arrives(from);
        self.arrives(to);
        self.marks(to, is_mine);
        for mark in all {
            self.marks(&format!("{new}{}", &mark.path[old.len()..]), mark.mine);
        }
    }

    /// Nobody knows how far it came: it may be the person's, at both places.
    fn is_unsure(&self, from: &str, to: &str, why: &Fault) {
        if !matches!(why, Fault::Exists | Fault::NotFound) {
            self.loses(from);
            self.loses(to);
        }
    }

    /// It counts as the person's from now on, and the folder that it is in isn't this line's alone.
    fn loses(&self, path: &str) {
        self.forget(path);
        self.arrives(path);
        self.marks(path, false);
    }

    /// The file that the person was asked about has made way.
    fn is_done(&self, path: &str) {
        let asked = self.yes.borrow().split_once(" is there already").map(|q| path::whole("/home", q.0));
        if asked.is_some_and(|a| path::same(&a, path)) {
            self.yes.borrow_mut().clear();
        }
    }

    fn was_asked(&self, path: &str) -> bool {
        let yes = self.yes.borrow();
        // A folder that is replaced goes with all that is in it. Of files on another computer only the name is said.
        let is_it = |what: &str| path::inside(path, &path::whole("/home", what)).is_some() || !what.contains('/') && path::same(path::name(path), what);
        self.all.get() || yes.split_once(" is there already").is_some_and(|q| is_it(q.0))
    }

    /// Whether something may come to this path.
    fn comes(&self, path: &str) -> Result<(), Fault> {
        self.may()?;
        if deed::is_kept(path) {
            return self.no(KEPT);
        }
        if deed::is_list(finished(path)) {
            return self.no(PLANT);
        }
        if self.foreign && deed::leads_out(path) { self.no(OUT) } else { Ok(()) }
    }

    /// Whether what is at this path may go from there.
    fn leaves(&self, path: &str) -> Result<(), Fault> {
        self.may()?;
        if !self.is_new(path) && (deed::is_kept(path) || errand::leads(path)) { self.no(KEPT) } else { Ok(()) }
    }

    /// Before something is read.
    fn hears(&self, path: &str, copies: Option<&Copies>) {
        if deed::is_private(path) {
            self.heard.set(true);
            // What is only copied goes where `keeps_key` has looked.
            let is_copied = copies.is_some_and(|c| c.0 == path || c.1 == finished(path));
            self.has_key.set(self.has_key.get() || !is_copied);
        }
    }

    /// What a key is in goes into no file whose name doesn't say so: there he could read it. Once it was read it may be in any words, and so in a name, too.
    fn keeps_key(&self, to: &str, copies: Option<&Copies>) -> Result<(), Fault> {
        if self.has_key.get() {
            return self.no(WAS_KEY);
        }
        let to = finished(to);
        copies.filter(|c| c.1 == to).map_or(Ok(()), |c| self.keeps_name(&c.0, to))
    }

    fn keeps_name(&self, from: &str, to: &str) -> Result<(), Fault> {
        let is_private = |p: &str| deed::is_private(finished(p));
        if is_private(from) && !is_private(to) { self.no(KEY) } else { Ok(()) }
    }

    fn stays(&self, from: &str, to: &str) -> Result<(), Fault> {
        let is_gone = |p: &str| path::inside(&bare(p), places::TMP).is_some();
        if is_gone(to) && !is_gone(from) && !self.is_all_mine(from) { self.no(LOST) } else { Ok(()) }
    }

    /// Before something is written at a place, `from` there on: what is there is looked at once. The answer: what is to be known of it when that is done, and
    /// also if it isn't, as nothing was there before.
    fn begins(&self, world: &mut dyn World, path: &str, from: u64) -> Answer<(Mark, bool)> {
        let over = from == 0;
        let known = self.mark(path).filter(|m| m.mine || m.open && !over);
        if let Some(known) = known {
            return Ready(Ok((known, false)));
        }
        self.comes(path)?;
        ready!(self.is_itself(world, path))?;
        let mark = |mine: bool| Mark { path: key(path), mine, open: true };
        match ready!(self.entry(world, path)) {
            Err(Fault::NotFound) => Ready(Ok((mark(true), true))),
            Err(why) => Ready(Err(why)),
            Ok(there) => {
                let whole = path::join(path::parent(path), &there.name);
                self.comes(&whole)?;
                let is_file = !matches!(there.kind, Kind::Folder | Kind::Value);
                if over && is_file && !self.was_asked(path) && !self.was_asked(&whole) {
                    return Ready(self.no(THERE));
                }
                if !over && is_file {
                    // Something else is there now than what it has begun to write.
                    if there.size != from {
                        return Ready(self.no(THERE));
                    }
                    let mut start = [0; 4];
                    let n = if deed::is_runnable(&whole) { 0 } else { ready!(self.start(world, path, &mut start))? };
                    let is_in_place = !whole.contains('.') && self.is_place(path::parent(&whole));
                    if deed::is_runnable(&whole) || is_in_place || deed::runs_by(&start[..n.min(4)]) {
                        return Ready(self.no(PLANT));
                    }
                }
                Ready(Ok((mark(over && is_file), false)))
            }
        }
    }
}

impl Guard {
    /// One call of whoever has it, which may come many times until it is done.
    fn call<T>(&self, call: String, mut f: impl FnMut() -> Answer<T>) -> Answer<T> {
        if self.asked.borrow().call != call {
            *self.asked.borrow_mut() = Asked { call, ..Asked::default() };
        }
        let done = f();
        if done.is_ready() {
            *self.asked.borrow_mut() = Asked::default();
        }
        done
    }

    fn entry(&self, world: &mut dyn World, path: &str) -> Answer<Entry> {
        if let Some(known) = self.asked.borrow().entries.iter().find(|e| e.0 == path) {
            return Ready(known.1.clone());
        }
        let entry = ready!(world.entry(path));
        self.asked.borrow_mut().entries.push((path.into(), entry.clone()));
        Ready(entry)
    }

    /// Whether all that is there on the way is called as it stands in the path.
    fn is_itself(&self, world: &mut dyn World, path: &str) -> Answer<()> {
        for end in path.match_indices('/').map(|m| m.0).chain([path.len()]) {
            let (part, name) = (&path[..end], path::name(&path[..end]));
            if !is_odd(name) {
                continue;
            }
            match ready!(self.entry(world, part)) {
                Ok(there) if !path::same(&there.name, name) => return Ready(self.no(OTHER)),
                Ok(_) | Err(Fault::NotFound | Fault::NotAFolder) => (),
                Err(why) => return Ready(Err(why)),
            }
        }
        Ready(Ok(()))
    }

    fn start(&self, world: &mut dyn World, path: &str, start: &mut [u8; 4]) -> Answer<usize> {
        let known = self.asked.borrow().starts.iter().find(|s| s.0 == path).map(|s| s.1.clone());
        let known = match known {
            Some(known) => known,
            None => {
                let known = ready!(world.read(path, 0, start)).map(|n| Vec::from(&start[..n.min(4)]));
                self.asked.borrow_mut().starts.push((path.into(), known.clone()));
                known
            }
        };
        Ready(known.map(|known| {
            start[..known.len()].copy_from_slice(&known);
            known.len()
        }))
    }

    /// Programs are looked for there.
    fn is_place(&self, folder: &str) -> bool {
        self.places.iter().any(|p| path::same(p, folder))
    }

    /// Before something new gets a name by which it may be started: nobody may mean something else by that. `start`: its first bytes.
    fn plants(&self, world: &mut dyn World, path: &str, start: &[u8]) -> Answer<()> {
        let path = finished(path);
        if self.was_asked(path) {
            return Ready(Ok(()));
        }
        // One byte may be the first of the two.
        let is_script = deed::is_runnable(path) || start == b"#" || start == [0x7F] || deed::runs_by(start);
        if is_script && deed::is_vacant(&self.vacant.borrow(), path) {
            return Ready(self.no(NAME));
        }
        let Some((name, is_sure)) = deed::starts_as(path) else {
            return Ready(if deed::is_runnable(path) && self.is_place(path::parent(path)) { self.no(NAME) } else { Ok(()) });
        };
        if self.is_place(path::parent(path)) || is_script && deed::is_taken(name) {
            return Ready(self.no(NAME));
        }
        if !is_script {
            return Ready(Ok(()));
        }
        // The one without an ending goes first, and these only come when nothing is here.
        let others = [(!is_sure).then(|| format!("{path}.sh")), Some(format!("{}/{name}.sh", places::OLD_BIN)), Some(format!("{}/{name}", places::OLD_BIN))];
        for other in others.into_iter().flatten() {
            if ready!(self.entry(world, &other)).is_ok() {
                return Ready(self.no(NAME));
            }
        }
        let mut games = self.games.borrow_mut();
        let games = games.get_or_insert_with(Hunt::new);
        ready!(games.all(world));
        // Elsewhere nobody is used to typing only its first letters, and only the whole name counts.
        let is_home = path::same(path::parent(path), path::HOME);
        let means = |rest: &str| is_home || rest.is_empty() || rest.starts_with('.') || rest.starts_with(" (");
        Ready(if games.names.iter().any(|n| path::behind(n, name).is_some_and(means)) { self.no(NAME) } else { Ok(()) })
    }

    /// The same for what comes from elsewhere as a whole.
    fn brings(&self, world: &mut dyn World, from: &str, to: &str) -> Answer<()> {
        if deed::starts_as(finished(to)).is_none() && !deed::is_runnable(finished(to)) {
            return Ready(Ok(()));
        }
        let mut start = [0; 4];
        let n = match ready!(self.entry(world, from)) {
            Ok(e) if !matches!(e.kind, Kind::Folder | Kind::Value) => ready!(self.start(world, from, &mut start))?,
            // `rename` says what is wrong.
            _ => return Ready(Ok(())),
        };
        self.plants(world, to, &start[..n.min(4)])
    }

    /// Whether it may get another path, as far as that is known without looking.
    fn goes(&self, from: &str, to: &str, copies: Option<&Copies>) -> Result<(), Fault> {
        self.leaves(from)?;
        self.stays(from, to)?;
        // What has such a name counts as half written: it would go with the line.
        if safe::is_new(path::name(to)) {
            return self.no(MORE);
        }
        self.keeps_name(from, to)?;
        self.keeps_key(to, copies)
    }

    /// Before something of the person's goes from there: whether nobody else may have that name then. Only when it is gone, as until then the same call comes again.
    fn vacates(&self, world: &mut dyn World, path: &str) -> Answer<bool> {
        if self.is_all_mine(path) || deed::is_vacant(&self.vacant.borrow(), path) {
            return Ready(Ok(false));
        }
        let is_folder = matches!(ready!(self.entry(world, path)), Ok(e) if e.kind == Kind::Folder);
        let counts = is_folder || deed::is_runnable(path) || !path::name(path).contains('.');
        if counts && self.vacant.borrow().len() >= MOST_VACANT {
            return Ready(self.no(MORE));
        }
        Ready(Ok(counts))
    }

    fn is_vacated(&self, path: &str, counts: bool, done: &Result<(), Fault>) {
        if counts && !matches!(done, Err(Fault::Exists | Fault::NotFound)) {
            self.vacant.borrow_mut().push(path.into());
        }
    }
}

const MOST_VACANT: usize = 1000;

/// Goes through the folders in which `run` looks, one in a turn.
struct Hunt {
    folders: Vec<String>,
    /// Sticks and shares come behind the card.
    others: bool,
    looked: usize,
    names: Vec<String>,
}

impl Hunt {
    fn new() -> Self {
        Self { folders: [commands::APPS].iter().chain(&commands::GAMES).map(|f| String::from(*f)).collect(), others: false, looked: 0, names: Vec::new() }
    }

    fn all(&mut self, world: &mut dyn World) -> Poll<()> {
        let Some(folder) = self.folders.last().cloned().filter(|_| self.looked < 1000) else {
            if core::mem::replace(&mut self.others, true) {
                return Ready(());
            }
            let sticks = world.volumes().into_iter().filter(|v| !v.name.is_empty()).map(|v| path::join("/usb", &v.name));
            let all = sticks.chain(world.mounts().into_iter().map(|m| path::join("/net", &m.name)));
            self.folders = all.flat_map(|other| commands::GAMES.map(|f| format!("{other}{f}"))).collect();
            self.looked = 0;
            return Poll::Pending;
        };
        let entries = ready!(world.list(&folder)).unwrap_or_default();
        self.folders.pop();
        self.looked += 1;
        for e in entries {
            match e.kind {
                Kind::Folder if self.folders.len() < 1000 => self.folders.push(path::join(&folder, &e.name)),
                Kind::Game | Kind::State if self.names.len() < MOST => self.names.push(e.name),
                _ => (),
            }
        }
        Poll::Pending
    }
}

/// The `World` of whoever has a guard.
pub struct Guarded<'a> {
    world: &'a mut dyn World,
    guard: &'a Guard,
    copies: Option<&'a Copies>,
    /// Before somebody who only looks got it.
    door: Option<Box<Door>>,
    link: Option<Link>,
}

impl<'a> Guarded<'a> {
    pub fn new(world: &'a mut dyn World, guard: &'a Guard, copies: Option<&'a Copies>) -> Self {
        Self { world, guard, copies, door: None, link: None }
    }

    /// What was changed at the door is as before.
    pub fn end(mut self) {
        let Some(mut was) = self.door.take() else { return };
        let now = self.world.door();
        // What is near may be looked for, and the screen looked at.
        was.steer = now.steer.clone();
        if let None | Some(Seek::Look(_)) = now.air.seek {
            (was.air.seek, was.air.done, was.air.why) = (now.air.seek, now.air.done, now.air.why.clone());
        }
        if let None | Some(Tune::Look) = now.wifi.tune {
            (was.wifi.tune, was.wifi.looked, was.wifi.done, was.wifi.why) = (now.wifi.tune.clone(), now.wifi.looked, now.wifi.done, now.wifi.why.clone());
        }
        (was.air.near, was.wifi.near) = (now.air.near.clone(), now.wifi.near.clone());
        if *was != *now {
            *now = *was;
            self.guard.broke.set(true);
            self.guard.shut.set(true);
        }
    }

    /// What a person hasn't been asked about, whoever it is.
    fn never(&self) -> Result<(), Fault> {
        if self.guard.sure { Ok(()) } else { self.guard.no(MORE) }
    }

    fn may(&self) -> Result<(), Fault> {
        self.guard.may()
    }

    /// For what has no answer.
    fn does(&self) -> bool {
        self.may().is_ok()
    }
}

impl World for Guarded<'_> {
    fn list(&mut self, path: &str) -> Answer<Vec<Entry>> {
        self.world.list(path)
    }

    fn entry(&mut self, path: &str) -> Answer<Entry> {
        self.world.entry(path)
    }

    fn remarks(&mut self, path: &str) -> Answer<Vec<String>> {
        self.world.remarks(path)
    }

    fn read(&mut self, path: &str, from: u64, buffer: &mut [u8]) -> Answer<usize> {
        let (guard, copies) = (self.guard, self.copies);
        if guard.sure {
            return self.world.read(path, from, buffer);
        }
        if !is_odd(path::name(path)) {
            if guard.looks && deed::is_secret(path) {
                return Ready(Err(Fault::Other(SECRET.into())));
            }
            guard.hears(path, copies);
            return self.world.read(path, from, buffer);
        }
        // The whole name says what it is.
        guard.call(format!("read {path} {from}"), || {
            if let Ok(there) = ready!(guard.entry(self.world, path)) {
                let whole = path::join(path::parent(path), &there.name);
                if guard.looks && deed::is_secret(&whole) {
                    return Ready(Err(Fault::Other(SECRET.into())));
                }
                guard.hears(&whole, None);
            }
            self.world.read(path, from, buffer)
        })
    }

    fn write(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<()> {
        let (guard, copies) = (self.guard, self.copies);
        guard.call(format!("write {path} {from}"), || {
            if guard.sure {
                ready!(guard.surely(self.world, path, (from == 0).then_some(data)))?;
                return self.world.write(path, from, data);
            }
            let (mark, is_first) = ready!(guard.begins(self.world, path, from))?;
            if from == 0 {
                ready!(guard.plants(self.world, path, data))?;
            }
            guard.keeps_key(path, copies)?;
            let done = ready!(self.world.write(path, from, data));
            guard.arrives(path);
            if done.is_ok() {
                guard.is_done(path);
            }
            if done.is_ok() || is_first {
                guard.puts(mark);
            } else {
                guard.loses(path);
            }
            Ready(done)
        })
    }

    fn make_folder(&mut self, path: &str) -> Answer<()> {
        let guard = self.guard;
        guard.call(format!("make {path}"), || {
            if guard.sure {
                // On the way to what they know.
                let plain = key(&places::plain(path));
                if !guard.told.borrow().iter().any(|t| path::inside(&t.0, &plain).is_some()) {
                    ready!(guard.surely(self.world, path, None))?;
                }
                return self.world.make_folder(path);
            }
            guard.comes(path)?;
            ready!(guard.is_itself(self.world, path))?;
            guard.keeps_key(path, None)?;
            let done = ready!(self.world.make_folder(path));
            if done.is_ok() {
                guard.arrives(path);
                guard.forget(path);
                guard.marks(path, true);
            }
            Ready(done)
        })
    }

    fn remove(&mut self, path: &str) -> Answer<()> {
        let guard = self.guard;
        if guard.sure {
            return self.world.remove(path);
        }
        guard.call(format!("remove {path}"), || {
            if !guard.is_new(path) {
                guard.leaves(path)?;
                ready!(guard.is_itself(self.world, path))?;
                let all = key(path);
                if !guard.was_asked(path) && !guard.given.borrow().iter().any(|g| path::inside(&all, g).is_some()) {
                    return Ready(guard.no(GONE));
                }
            }
            let counts = ready!(guard.vacates(self.world, path))?;
            let done = ready!(self.world.remove(path));
            guard.is_vacated(path, counts, &done);
            if done.is_ok() {
                guard.forget(path);
                guard.given.borrow_mut().retain(|g| *g != key(path));
                guard.is_done(path);
            }
            Ready(done)
        })
    }

    fn rename(&mut self, from: &str, to: &str) -> Answer<()> {
        let (guard, copies) = (self.guard, self.copies);
        guard.call(format!("rename {from} {to}"), || {
            if guard.sure {
                ready!(guard.surely_goes(self.world, from, to))?;
                return self.world.rename(from, to);
            }
            guard.goes(from, to, copies)?;
            guard.comes(to)?;
            ready!(guard.is_itself(self.world, from))?;
            ready!(guard.is_itself(self.world, to))?;
            ready!(guard.brings(self.world, from, to))?;
            // Only its letters get bigger or smaller.
            let counts = ready!(guard.vacates(self.world, from))? && bare(from) != bare(to);
            let done = ready!(self.world.rename(from, to));
            guard.is_vacated(from, counts, &done);
            match &done {
                Ok(()) => guard.moved(from, to),
                Err(why) => guard.is_unsure(from, to, why),
            }
            Ready(done)
        })
    }

    fn replace(&mut self, from: &str, to: &str) -> Answer<()> {
        let (guard, copies) = (self.guard, self.copies);
        guard.call(format!("replace {from} {to}"), || {
            if guard.sure {
                ready!(guard.surely_goes(self.world, from, to))?;
                return self.world.replace(from, to);
            }
            guard.goes(from, to, copies)?;
            ready!(guard.is_itself(self.world, from))?;
            ready!(guard.begins(self.world, to, 0))?;
            ready!(guard.brings(self.world, from, to))?;
            // Only its letters get bigger or smaller.
            let counts = ready!(guard.vacates(self.world, from))? && bare(from) != bare(to);
            let done = ready!(self.world.replace(from, to));
            guard.is_vacated(from, counts, &done);
            match &done {
                Ok(()) => {
                    guard.moved(from, to);
                    guard.is_done(to);
                }
                Err(why) => guard.is_unsure(from, to, why),
            }
            Ready(done)
        })
    }

    fn room(&mut self, path: &str) -> Answer<Room> {
        self.world.room(path)
    }

    fn leaves_room(&mut self, path: &str, len: usize) -> Answer<()> {
        self.world.leaves_room(path, len)
    }

    fn queue(&mut self, path: &str) -> Option<u32> {
        self.world.queue(path)
    }

    fn settle(&mut self, path: &str) -> Answer<()> {
        self.world.settle(path)
    }

    fn sync(&mut self) -> Answer<()> {
        self.world.sync()
    }

    fn make(&self) -> Make {
        self.world.make()
    }

    fn doubt(&mut self, path: &str) -> Answer<()> {
        self.world.doubt(path)
    }

    fn memory(&self) -> Vec<(&'static str, u64, u64)> {
        self.world.memory()
    }

    fn tasks(&self) -> Vec<Task> {
        self.world.tasks()
    }

    fn kill(&mut self, a: u32) -> Answer<()> {
        self.never()?;
        self.world.kill(a)
    }

    fn volumes(&self) -> Vec<Volume> {
        self.world.volumes()
    }

    fn devices(&self) -> (Vec<Device>, u32) {
        self.world.devices()
    }

    fn eject(&mut self, name: &str) -> Answer<Vec<String>> {
        self.may()?;
        // Another disk may have its name then.
        self.guard.known.borrow_mut().clear();
        self.guard.given.borrow_mut().clear();
        self.world.eject(name)
    }

    fn media(&self) -> Vec<Media> {
        self.world.media()
    }

    fn may_format(&self, number: u32, how: &Format) -> Result<String, Fault> {
        self.world.may_format(number, how)
    }

    fn format(&mut self, a: u32, b: &Format) -> Answer<String> {
        self.never()?;
        self.world.format(a, b)
    }

    fn formatted(&self) -> Option<(u64, u64)> {
        self.world.formatted()
    }

    fn platters(&mut self) -> Vec<Platter> {
        self.world.platters()
    }

    /// Who reads says what is there. Where that goes is looked at elsewhere (`errand::here`): blocks have no names.
    fn platter(&mut self, number: u32, deed: &BlockDeed) -> Answer<Vec<u8>> {
        if !matches!(deed, BlockDeed::Read { .. }) {
            self.guard.disks()?;
        }
        self.world.platter(number, deed)
    }

    fn patch(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<()> {
        self.guard.patches(path)?;
        self.world.patch(path, from, data)
    }

    fn mounts(&self) -> Vec<Mounted> {
        self.world.mounts()
    }

    fn mount(&mut self, a: &Mount) -> Answer<()> {
        self.never()?;
        self.world.mount(a)
    }

    fn keep_mount(&mut self, a: &str, b: bool) -> Result<(), Fault> {
        self.never()?;
        self.world.keep_mount(a, b)
    }

    fn unmount(&mut self, a: &str) -> Answer<()> {
        self.never()?;
        self.world.unmount(a)
    }

    fn home(&self) -> Where {
        self.world.home()
    }

    fn hold(&mut self, a: bool) -> Answer<()> {
        self.never()?;
        self.world.hold(a)
    }

    fn copied(&mut self, from: &str, to: &str) -> Answer<Option<String>> {
        self.world.copied(from, to)
    }

    fn set_home(&mut self, a: Option<&str>) -> Answer<()> {
        self.never()?;
        self.world.set_home(a)
    }

    fn fit(&mut self, a: &str, b: &str) -> Answer<()> {
        self.never()?;
        self.world.fit(a, b)
    }

    fn beside(&self, name: &str) -> (Vec<String>, bool) {
        self.world.beside(name)
    }

    fn is_from_usb(&self) -> bool {
        self.world.is_from_usb()
    }

    fn boot_order(&self) -> Option<u32> {
        self.world.boot_order()
    }

    fn growth(&mut self) -> Answer<Growth> {
        self.world.growth()
    }

    fn grow(&mut self) -> Answer<()> {
        self.never()?;
        self.world.grow()
    }

    fn restart(&mut self) -> Answer<()> {
        self.never()?;
        self.world.restart()
    }

    fn power_off(&mut self, a: bool) -> Answer<()> {
        self.never()?;
        self.world.power_off(a)
    }

    fn blank_disk(&self, path: &str, name: Option<&str>) -> Option<Vec<u8>> {
        self.world.blank_disk(path, name)
    }

    fn start(&mut self, path: &str) -> Answer<()> {
        self.may()?;
        self.world.start(path)
    }

    fn start_with(&mut self, app: &str, words: &str) -> Answer<()> {
        self.may()?;
        self.world.start_with(app, words)
    }

    fn guest(&self) -> Option<Guest> {
        self.world.guest()
    }

    fn guest_at(&mut self) -> Option<String> {
        self.world.guest_at()
    }

    fn crash(&mut self) -> Option<String> {
        self.world.crash()
    }

    fn is_changing(&self) -> bool {
        self.world.is_changing()
    }

    fn guest_picture(&self) -> Option<Arc<Picture>> {
        self.world.guest_picture()
    }

    fn freeze(&mut self) -> Result<(), Fault> {
        self.may()?;
        self.world.freeze()
    }

    fn go_on(&mut self) -> Result<(), Fault> {
        self.may()?;
        self.world.go_on()
    }

    fn disks(&self) -> Option<Disks> {
        self.world.disks()
    }

    fn insert_disk(&mut self, drive: usize, disk: Option<usize>) -> Result<(), Fault> {
        self.may()?;
        self.world.insert_disk(drive, disk)
    }

    fn options(&self) -> Vec<Choice> {
        self.world.options()
    }

    fn set_option(&mut self, name: &str, value: usize) -> Result<(), Fault> {
        self.may()?;
        self.world.set_option(name, value)
    }

    fn for_all(&self) -> Vec<Choice> {
        self.world.for_all()
    }

    fn set_for_all(&mut self, name: &str, value: usize) -> Result<(), Fault> {
        self.may()?;
        self.world.set_for_all(name, value)
    }

    fn machines(&self) -> (Vec<&'static str>, Option<usize>) {
        self.world.machines()
    }

    fn set_machine(&mut self, machine: usize) {
        if self.does() {
            self.world.set_machine(machine);
        }
    }

    fn pad(&self, all: bool) -> Option<Pad> {
        self.world.pad(all)
    }

    /// An empty line takes the person's own buttons away.
    fn set_pad(&mut self, all: bool, line: &str) -> Result<(), Fault> {
        if line.is_empty() {
            self.never()?;
        }
        self.may()?;
        self.world.set_pad(all, line)
    }

    fn reset(&mut self, a: bool) -> Result<(), Fault> {
        self.never()?;
        self.world.reset(a)
    }

    fn opened(&self) -> Vec<Open> {
        self.world.opened()
    }

    fn bring(&mut self, id: u32) -> Answer<()> {
        self.may()?;
        self.world.bring(id)
    }

    fn save(&mut self, a: u32, b: u8) -> Answer<()> {
        self.never()?;
        self.world.save(a, b)
    }

    fn close(&mut self, a: u32) -> Result<(), Fault> {
        self.never()?;
        self.world.close(a)
    }

    fn end(&mut self) -> Result<(), Fault> {
        self.never()?;
        self.world.end()
    }

    fn last_game(&self) -> Option<(String, String)> {
        self.world.last_game()
    }

    fn start_tool(&mut self, file: &Arc<Vec<u8>>, begin: &Begin) -> Answer<u32> {
        self.world.start_tool(file, begin)
    }

    fn look_at_tool(&mut self, id: u32) -> Option<flyback_home::Look> {
        self.world.look_at_tool(id)
    }

    fn tell_tool(&mut self, id: u32, reply: process::Reply) {
        self.world.tell_tool(id, reply);
    }

    fn resize_tool(&mut self, id: u32, size: (u16, u16)) {
        self.world.resize_tool(id, size);
    }

    fn end_tool(&mut self, id: u32) {
        self.world.end_tool(id);
    }

    fn helper(&mut self, name: &str) -> Answer<Option<String>> {
        self.world.helper(name)
    }

    fn is_ours(&mut self, name: &str, sum: &[u8; 32]) -> Answer<bool> {
        self.world.is_ours(name, sum)
    }

    fn steer(&mut self, message: &[u8]) -> Answer<Vec<u8>> {
        self.world.steer(message)
    }

    fn fed(&mut self) -> Answer<Option<Vec<u8>>> {
        self.world.fed()
    }

    fn intro(&mut self) {
        if self.does() {
            self.world.intro();
        }
    }

    fn saver(&mut self, name: &'static str) {
        if self.does() {
            self.world.saver(name);
        }
    }

    fn menus(&self) -> Menus {
        self.world.menus()
    }

    fn playing(&self) -> Option<Playing> {
        self.world.playing()
    }

    fn strain(&self) -> Option<&'static str> {
        self.world.strain()
    }

    fn wish(&mut self, wish: Wish) {
        if self.does() {
            self.world.wish(wish);
        }
    }

    fn receive(&mut self, on: bool) {
        if !on && self.does() || self.never().is_ok() {
            self.world.receive(on);
        }
    }

    fn receiving(&self) -> Option<String> {
        self.world.receiving()
    }

    fn door(&mut self) -> &mut Door {
        if self.door.is_none() && !self.guard.sure {
            self.door = Some(Box::new(self.world.door().clone()));
        }
        self.world.door()
    }

    fn net(&mut self) -> &mut dyn Net {
        if !self.guard.looks && !self.guard.foreign && !self.guard.has_key.get() {
            return self.world.net();
        }
        self.link = self.world.net().link_now();
        self
    }

    fn setting(&self, name: &str) -> Option<Setting> {
        self.world.setting(name)
    }

    fn set(&mut self, name: &str, value: i32) -> Result<(), Fault> {
        if deed::LINES.iter().any(|l| path::same(l, name)) {
            self.never()?;
        }
        self.may()?;
        self.world.set(name, value)
    }

    fn settings(&self) -> &'static [&'static str] {
        self.world.settings()
    }

    fn changed(&self) -> Vec<String> {
        self.world.changed()
    }

    fn modes(&self) -> (Vec<(&'static str, u32)>, Option<usize>) {
        self.world.modes()
    }

    fn start_mode(&self) -> Option<&'static str> {
        self.world.start_mode()
    }

    fn set_start_mode(&mut self, name: Option<&str>) -> Result<(), Fault> {
        self.may()?;
        self.world.set_start_mode(name)
    }

    fn board(&self) -> Board {
        self.world.board()
    }

    fn geometry(&self, mode: Option<&str>, pc: bool) -> Option<Geometry> {
        self.world.geometry(mode, pc)
    }

    fn set_geometry(&mut self, mode: Option<&str>, pc: bool, values: &[i16]) -> Result<Vec<i16>, Fault> {
        self.may()?;
        self.world.set_geometry(mode, pc, values)
    }

    fn shows_pc(&self) -> bool {
        self.world.shows_pc()
    }

    fn sound(&mut self, event: Event, trial: bool) {
        self.world.sound(event, trial);
    }

    fn tone(&mut self, name: &'static str) {
        if self.does() {
            self.world.tone(name);
        }
    }

    fn play(&mut self, voice: Box<dyn Voice>) -> bool {
        self.does() && self.world.play(voice)
    }

    fn overlay(&self) -> bool {
        self.world.overlay()
    }

    fn outputs(&self) -> (bool, bool) {
        self.world.outputs()
    }

    fn now(&self) -> u64 {
        self.world.now()
    }

    fn zone(&self) -> Zone {
        self.world.zone()
    }

    fn set_zone(&mut self, zone: Zone) {
        if self.does() {
            self.world.set_zone(zone);
        }
    }
}

/// The network for whoever may only know that it is there. The cable of the drives leads into none.
impl Guarded<'_> {
    fn cable(&mut self, line: LineId) -> Option<&mut dyn Net> {
        (self.guard.cable.get() == Some(line)).then(|| self.world.net())
    }
}

impl Net for Guarded<'_> {
    fn link(&self) -> Option<Link> {
        self.link.clone()
    }

    fn open(&mut self, way: Way) -> Result<LineId, Fault> {
        if way != Way::Floppy {
            return Err(Fault::Other("nobody was asked whether this may go into the network".into()));
        }
        let line = self.world.net().open(way)?;
        self.guard.cable.set(Some(line));
        Ok(line)
    }

    fn stage(&mut self, line: LineId) -> Stage {
        self.cable(line).map_or(Stage::Failed(Fault::NotFound), |net| net.stage(line))
    }

    fn send(&mut self, line: LineId, data: &[u8]) -> usize {
        self.cable(line).map_or(0, |net| net.send(line, data))
    }

    fn send_to(&mut self, _: LineId, _: SocketAddrV4, _: &[u8], _: Option<u8>) -> Option<u64> {
        None
    }

    fn echo(&mut self, _: LineId, _: flyback_home::Ipv4Addr, _: u16, _: usize, _: Option<u8>) -> Option<u64> {
        None
    }

    fn news(&mut self, line: LineId) -> Option<News> {
        self.cable(line)?.news(line)
    }

    fn finish(&mut self, line: LineId) {
        if let Some(net) = self.cable(line) {
            net.finish(line);
        }
    }

    fn answer(&mut self, _: LineId, _: Reply) {}
    fn resize(&mut self, _: LineId, _: (u16, u16)) {}

    fn close(&mut self, line: LineId) {
        if let Some(net) = self.cable(line) {
            net.close(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::{format, vec::Vec};

    /// A method with a body of its own in the trait would be used in silence, and go past what is behind it.
    #[test]
    fn nothing_is_left_out() {
        let (all, here) = (include_str!("../../home/src/world.rs"), include_str!("guard.rs"));
        let all = all.split("pub trait World {").nth(1).unwrap().split("\n}").next().unwrap();
        let here = here.split("impl World for Guarded").nth(1).unwrap().split("\n}").next().unwrap();
        let names: Vec<&str> = all.lines().filter_map(|l| l.strip_prefix("    fn ")?.split('(').next()).collect();
        assert!(names.len() > 90);
        for name in names {
            assert!(here.contains(&format!("    fn {name}(")), "{name}");
        }
    }
}
