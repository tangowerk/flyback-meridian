//! `get`: looks for programs in the network, loads one, and puts it where the system for it looks. It knows the Internet Archive and CSDb, and what a person
//! has written into a list of their own. Whether somebody may have what is there is theirs to know, and it says so once.
//!
//! CSDb is made for people, and is only asked when one of them presses a key: here nothing fetches ahead, by itself, or from a script. No list outlives its page.

mod page;

use crate::{
    errand::{Favour, favour},
    board::Board,
    commands::{is_seen, none, piece, say_all},
    fit::{self, Column},
    fetch, notes,
    parse::{Word, quote},
    path,
    safe::Pen,
    streams::Input,
    sums::{Md5, hex},
    table::{Flags, how_to},
    text,
    unzip,
    work::{Ctx, Out, Res, says},
};
use alloc::{collections::BTreeSet, format, string::{String, ToString}, vec, vec::Vec};
use core::{cell::Cell, future::{Future, poll_fn}, pin::pin, task::Poll::{Pending, Ready}};
use flyback_catalog::{Detail, File, Found, List, Place, archive, csdb, decoded, name_of, own};
use flyback_classic::text::clean;
use flyback_files::is_name;
use flyback_home::{Fault, Ink, places};
use flyback_systems::{System, has_ending, is_zip};
use flyback_web::Url;
use flyback_zip::Entry;

/// Sources of one's own. That it is there also says that somebody has read [`FIRST`].
const FILE: &str = places::SOURCES;
const FIRST: &str = "What is there is the work of others. Whether you may load and use it is up to you to know: Flyback only fetches it.";
/// Where a .zip is until its files are where they belong.
pub(crate) const SCRATCH: &str = "/tmp/get.zip";
/// Folders for what it loads, beside those that somebody names.
pub(crate) const FOLDERS: [&str; 3] = ["/games", "/music", "/pictures"];
/// From here on it asks first, and more than that no disk takes in one file.
const LARGE: u64 = 16 << 20;
const MOST: u64 = u32::MAX as u64;
/// Files in a .zip.
const MOST_FILES: usize = 2000;
/// Letters of a name.
const LONGEST: usize = 80;
const TELL_US: u64 = 300_000;

pub(crate) enum Source {
    Archive,
    Csdb,
    Own(own::Source),
}

impl Source {
    fn name(&self) -> &str {
        match self {
            Source::Archive => "archive",
            Source::Csdb => "csdb",
            Source::Own(own) => &own.name,
        }
    }

    fn title(&self) -> &str {
        match self {
            Source::Archive => "Internet Archive",
            Source::Csdb => "CSDb",
            Source::Own(own) => &own.name,
        }
    }
}

/// What `get` is told besides words.
#[derive(Default)]
struct Told {
    /// Only what has a licence.
    free: bool,
    /// Replaces what is there, and loads what is large.
    sure: bool,
    system: Option<System>,
    /// The file goes there, as it is.
    to: Option<String>,
}

/// Who is asked, and hears how far it is.
pub(crate) enum Front<'a> {
    Page(&'a mut Board),
    Words(&'a Ctx),
}

impl Front<'_> {
    /// `None`: nobody has chosen one, or nobody is there.
    async fn choose(&mut self, title: &str, words: &str, choices: &[&str]) -> Option<usize> {
        match self {
            Front::Page(board) => board.choose(title, words, choices).await,
            Front::Words(ctx) if ctx.sure => None,
            Front::Words(ctx) => Some(ctx.ask(words.into(), choices).await),
        }
    }

    /// Goes on with this until it is done, and tells about it. `None`: somebody has pressed a key.
    async fn watch<T>(&mut self, tells: &dyn Fn() -> String, work: impl Future<Output = T>) -> Option<T> {
        let mut work = pin!(work);
        let mut told = 0;
        let mut begun = None;
        poll_fn(|cx| {
            if let Ready(done) = work.as_mut().poll(cx) {
                return Ready(Some(done));
            }
            let now = match self {
                Front::Page(board) => board.now(),
                Front::Words(ctx) => ctx.port.borrow().now,
            };
            // The key that has begun it may still be down.
            let begun = *begun.get_or_insert(now);
            if let Front::Page(board) = self
                && board.is_touched()
                && now > begun + TELL_US
            {
                return Ready(None);
            }
            if told == 0 || now >= told + TELL_US {
                told = now.max(1);
                match self {
                    Front::Page(board) => {
                        board.note(&format!("{}   any key stops", tells()));
                        board.show();
                    }
                    Front::Words(ctx) => ctx.status(tells()),
                }
            }
            Pending
        }).await
    }

    fn is_page(&self) -> bool {
        matches!(self, Front::Page(_))
    }
}

/// Only what is its own: whoever could lead it elsewhere could give it anything.
fn is_archives(url: &Url) -> bool {
    url.secure && (url.host == archive::HOST || url.host.strip_suffix(archive::HOST).is_some_and(|h| h.ends_with('.')))
}

fn is_csdbs(url: &Url) -> bool {
    csdb::is_its(&url.host)
}

const PEOPLE: &str = "CSDb only answers people: get without anything else, S, and there CSDb";

/// `page` begins at 1.
async fn search(ctx: &Ctx, source: &Source, words: &str, page: usize, free: bool) -> Res<List> {
    let missing = || String::from("there is no word to look for");
    let named = |why| format!("{}: {why}", source.title());
    let mut list = match source {
        Source::Archive => {
            let ask = archive::search(words, page, free).ok_or_else(missing)?;
            let (answer, from) = fetch::bring_from(ctx, &ask, archive::MOST_LIST, &is_archives).await?;
            if !is_archives(&from) {
                return Err(named(format!("it leads to {}", from.place())));
            }
            archive::list(&answer).map_err(named)?
        }
        Source::Csdb => {
            let ask = csdb::search(words).ok_or_else(missing)?;
            // If there is only one the answer leads to its page, which is for people. What it is comes from elsewhere.
            let (answer, from) = fetch::bring_from(ctx, &ask, csdb::MOST_LIST, &|url| is_csdbs(url) && csdb::release(&url.path).is_none()).await?;
            match csdb::release(&from.path) {
                Some(id) => List { found: vec![one_of_csdb(id)], all: None },
                None if !is_csdbs(&from) => return Err(named(format!("it leads to {}", from.place()))),
                None => csdb::list(&answer).map_err(named)?,
            }
        }
        Source::Own(own) => {
            let ask = own.ask(words);
            if Url::parse(&ask).is_ok_and(|url| is_csdbs(&url)) {
                return Err(PEOPLE.into());
            }
            let (answer, from) = fetch::bring_from(ctx, &ask, own::MOST_LIST, &|url| !is_csdbs(url)).await?;
            own.list(words, &from, &answer).map_err(named)?
        }
    };
    if free {
        list.found.retain(|f| !f.licence.is_empty());
    }
    Ok(list)
}

fn one_of_csdb(id: &str) -> Found {
    Found { title: format!("Release {id}"), place: Place::Item(id.into()), ..Found::default() }
}

async fn detail(ctx: &Ctx, source: &Source, found: &Found) -> Res<Detail> {
    let id = match &found.place {
        Place::File(address) => return Ok(only(found.clone(), address.clone())),
        Place::Item(id) => id,
    };
    let (ask, most, may): (_, _, fetch::Allowed) = match source {
        Source::Csdb => (csdb::item(id), csdb::MOST_DETAIL, &is_csdbs),
        _ => (archive::item(id), archive::MOST_DETAIL, &is_archives),
    };
    let (answer, from) = fetch::bring_from(ctx, &ask, most, may).await?;
    if !may(&from) {
        return Err(format!("{}: it leads to {}", source.title(), from.place()));
    }
    let mut detail = if matches!(source, Source::Csdb) { csdb::detail(id, &answer) } else { archive::detail(id, &answer) }?;
    detail.files.sort_by_key(|f| rank(&f.name));
    Ok(detail)
}

/// For something of which only its file is known.
fn only(about: Found, address: String) -> Detail {
    let name = Some(name_of(&address)).filter(|n| !n.is_empty()).unwrap_or_else(|| about.title.clone());
    let files = vec![File { name, address, size: about.size, md5: None }];
    Detail { about, files, ..Detail::default() }
}

/// The smaller, the more likely it is what somebody wants to have: games, packed ones, music and pictures, all others.
fn rank(name: &str) -> u8 {
    match System::of_file(name) {
        _ if is_zip(name) => 1,
        Some(system) if system.about().app => 2,
        Some(_) => 0,
        None => 3,
    }
}

/// The one of its files that is meant if nobody names one.
fn best(files: &[File]) -> Option<&File> {
    let first = files.first()?;
    let next = files.get(1);
    (rank(&first.name) < 3 && next.is_none_or(|n| rank(&n.name) > rank(&first.name)) || next.is_none()).then_some(first)
}

/// The system that a source means.
fn hint(source: &Source, kind: &str) -> Option<System> {
    let kind = kind.to_ascii_lowercase();
    let folder = match source {
        Source::Csdb => "c64",
        _ if kind.contains("dos") => "pc",
        _ if kind.starts_with("c64") || kind.contains("vice") => "c64",
        _ if kind.starts_with("ami") => "amiga",
        _ if kind.starts_with("mac") => "mac",
        _ if kind.starts_with("vect") => "vectrex",
        _ if kind.contains("spectrum") => "spectrum",
        _ if kind.contains("genesis") || kind.starts_with("megadri") => "md",
        _ if kind.starts_with("atari") && kind.contains("2600") => "a2600",
        _ => kind.split_whitespace().next()?,
    };
    System::of_folder(folder)
}

fn folder(system: System) -> String {
    match system.about().home {
        "" => format!("/games/{}", system.folder()),
        home => format!("/{home}"),
    }
}

/// Those that can load it. A .zip isn't asked for here.
fn systems(name: &str) -> Vec<System> {
    System::every().filter(|s| s.can_load(name)).collect()
}

/// A name that a file can have here, from one that a stranger has given.
fn safe(name: &str) -> String {
    let name: String = clean(name).chars().map(|c| if "\"*/:<>?\\|~".contains(c) { '_' } else { c }).collect();
    let name = name.trim().trim_end_matches(['.', ' ']).trim_start_matches('.');
    let name = match name.rsplit_once('.').filter(|n| n.1.len() <= 8) {
        Some((stem, ending)) => format!("{}.{ending}", stem.chars().take(LONGEST).collect::<String>().trim_end()),
        None => name.chars().take(LONGEST).collect::<String>().trim_end().into(),
    };
    if is_name(&name) { name } else { "program".into() }
}

/// Without its ending.
fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |n| n.0)
}

/// What is there now.
struct Stored {
    /// The file or the folder.
    path: String,
    bytes: u64,
    files: usize,
    /// What can be started of it.
    starts: Option<String>,
    more: String,
}

/// The shell itself tells stories.
fn begins(path: &str) -> String {
    format!("run {} begins it", quote(path, false))
}

impl Stored {
    fn of(path: String, bytes: u64) -> Self {
        let system = System::of_path(&path).filter(|_| !is_zip(&path));
        let more = system.filter(|s| s.is_text()).map_or(String::new(), |_| begins(&path));
        Self { starts: system.filter(|s| !s.is_text()).map(|_| path.clone()), path, bytes, files: 1, more }
    }

    fn says(&self) -> String {
        let files = if self.files > 1 { format!("{}, ", text::count(self.files, "file")) } else { String::new() };
        format!("saved: {}, {files}{}", path::shown(&self.path), text::size(self.bytes))
    }
}

/// Loads a file and puts it where it belongs.
struct Loader<'a, 'b> {
    ctx: &'a Ctx,
    front: &'a mut Front<'b>,
    told: &'a Told,
    /// The system its source means.
    hint: Option<System>,
    /// Where the file is until it is where it belongs: `SCRATCH`, or one that was here already.
    from: &'a str,
}

impl Loader<'_, '_> {
    fn is_sure(&self) -> bool {
        self.told.sure || self.ctx.sure
    }

    /// `None`: somebody didn't want to.
    async fn load(&mut self, file: &File) -> Res<Option<Stored>> {
        if file.address.starts_with("ftp://") {
            return Err(format!("this is on a server for ftp: ftp {} fetches it", file.address));
        }
        let name = safe(path::name(&file.name));
        if is_zip(&name) && self.told.to.is_none() {
            // Somebody may have taken its folder away.
            unzip::way(self.ctx, path::parent(SCRATCH), &mut String::new()).await?;
            let there = self.ctx.look(SCRATCH).await?.is_some();
            let done = match self.fetch(file, SCRATCH, there).await {
                Ok(true) => match self.ctx.settle(SCRATCH).await {
                    Ok(()) => self.unpack(&name).await,
                    Err(why) => Err(why),
                },
                Ok(false) => return Ok(None),
                Err(why) => return Err(why),
            };
            let _ = self.ctx.remove(SCRATCH).await;
            return done;
        }
        let Some((to, over)) = self.goal(&name).await? else { return Ok(None) };
        if !self.fetch(file, &to, over).await? {
            return Ok(None);
        }
        // Until then the card doesn't list it.
        self.ctx.settle(&to).await?;
        let size = self.ctx.find(&to).await?.entry.size;
        Ok(Some(Stored::of(to, size)))
    }

    /// The same for a file that is here already: from there on it is one that was just loaded.
    async fn bring(&mut self, found: &crate::work::Found) -> Res<Option<Stored>> {
        let (ctx, name) = (self.ctx, safe(path::name(&found.path)));
        if is_zip(&name) && self.told.to.is_none() {
            let done = self.unpack(&name).await?;
            if done.is_some() {
                let _ = ctx.remove(self.from).await;
            }
            return Ok(done);
        }
        let Some((to, over)) = self.goal(&name).await? else { return Ok(None) };
        let moved = if over { ctx.replace(self.from, &to).await } else { ctx.rename(self.from, &to).await };
        // From one disk to the other nothing gets a new name.
        if moved.is_err() {
            self.copy(found.entry.size, &to, over).await?;
            let _ = ctx.remove(self.from).await;
        }
        ctx.settle(&to).await?;
        Ok(Some(Stored::of(to, found.entry.size)))
    }

    fn is_here(&self) -> bool {
        self.from != SCRATCH
    }

    /// Where a single file goes, and whether one is there that makes way.
    async fn goal(&mut self, name: &str) -> Res<Option<(String, bool)>> {
        if let Some(to) = &self.told.to {
            let mut to = to.clone();
            if self.ctx.look(&to).await?.is_some_and(|f| f.is_folder()) {
                to = path::join(&to, name);
            }
            return self.may(to).await;
        }
        let all = systems(name);
        let system = match self.told.system.or(self.hint.filter(|h| all.contains(h))) {
            Some(system) => Some(system),
            None if all.is_empty() => None,
            // Some endings anything has.
            None if all.len() == 1 && System::of_file(name).is_some() => Some(all[0]),
            None => match self.ask_system(name, &all).await? {
                Some(system) => system,
                None => return Ok(None),
            },
        };
        match system {
            Some(system) => {
                let folder = folder(system);
                unzip::way(self.ctx, &folder, &mut String::new()).await?;
                self.may(path::join(&folder, name)).await
            }
            None => self.elsewhere(name).await,
        }
    }

    /// `Some(None)`: none of them.
    async fn ask_system(&mut self, name: &str, all: &[System]) -> Res<Option<Option<System>>> {
        let titles: Vec<&str> = all.iter().map(|s| s.about().title).chain(["None of them"]).collect();
        let words = format!("For which system is {name}?");
        match self.front.choose("System", &words, &titles).await {
            Some(i) => Ok(Some(all.get(i).copied())),
            None if self.front.is_page() => Ok(None),
            None => Err(format!("{words} -t {} says it", all.iter().map(|s| s.folder()).collect::<Vec<_>>().join(" or -t "))),
        }
    }

    /// Nobody here knows what it is.
    async fn elsewhere(&mut self, name: &str) -> Res<Option<(String, bool)>> {
        if self.is_here() {
            return Err(format!("Flyback doesn't know what to do with {name}"));
        }
        if let Front::Page(board) = &mut self.front {
            return board.place(name, "program").await;
        }
        self.may(self.ctx.whole(name)).await
    }

    async fn may(&mut self, to: String) -> Res<Option<(String, bool)>> {
        let Some(old) = self.ctx.look(&to).await? else { return Ok(Some((to, false))) };
        if old.is_folder() {
            return Err(says(&to, &Fault::Exists));
        }
        let words = format!("{} is there already. Replace it?", path::shown(&to));
        let may = self.is_sure() || self.front.choose("Save", &words, &["Replace", "Keep"]).await == Some(0);
        Ok(may.then_some((to, true)))
    }

    /// False: somebody didn't want to wait, or not so much.
    async fn fetch(&mut self, file: &File, to: &str, over: bool) -> Res<bool> {
        let url = Url::parse(&file.address).map_err(|why| format!("{}: {why}", file.address))?;
        if is_csdbs(&url) && !self.front.is_page() {
            return Err(PEOPLE.into());
        }
        let ours = |url: &Url| is_archives(url);
        let is_page = self.front.is_page();
        let any = |url: &Url| is_page || !is_csdbs(url);
        let may: fetch::Allowed = if is_archives(&url) { &ours } else { &any };
        let mut most = if self.is_sure() { MOST } else { LARGE };
        let mut too = file.size.filter(|s| *s > most);
        loop {
            if let Some(size) = too {
                if most == MOST || size > MOST {
                    return Err(format!("{}: {} is more than one file can have here", file.name, text::size(size)));
                }
                if self.front.choose("Load", &format!("{} has {}. Load it?", file.name, text::size(size)), &["Load", "No"]).await != Some(0) {
                    return if self.front.is_page() || !self.ctx.sure { Ok(false) } else { Err(format!("{} has {}: -f loads it", file.name, text::size(size))) };
                }
                most = MOST;
            }
            let mut pen = Pen::on(self.ctx, to, over, piece(to)).await;
            let (far, large) = (Cell::new((0, file.size)), Cell::new(None));
            let mut sum = file.md5.as_ref().map(|_| Md5::new());
            let mut each = |data: &[u8], all: Option<u64>| {
                let bytes = far.get().0 + data.len() as u64;
                far.set((bytes, all.or(file.size)));
                let size = all.unwrap_or(0).max(bytes);
                if size > most {
                    large.set(Some(size));
                    return Err("it is too large".into());
                }
                if let Some(sum) = &mut sum {
                    sum.update(data);
                }
                Ok(())
            };
            let tells = || {
                let (bytes, all) = far.get();
                match all {
                    Some(all) if all > 0 => format!("{} of {}, {} %", text::size(bytes), text::size(all), (bytes * 100 / all).min(100)),
                    _ => text::size(bytes),
                }
            };
            let done = self.front.watch(&tells, fetch::pour(self.ctx, &file.address, &mut pen, &mut each, may)).await;
            let mut done = match done {
                Some(done) => done,
                None => {
                    pen.give_up().await;
                    return Ok(false);
                }
            };
            if let (Some(sum), Some(wanted), true) = (sum, &file.md5, done.is_ok())
                && hex(&sum.finish()) != *wanted
            {
                done = Err(format!("{}: what came isn't what the server says it has. Try it again", file.name));
            }
            if done.is_ok() {
                done = pen.finish().await;
            }
            let Err(why) = done else { return Ok(true) };
            pen.give_up().await;
            too = large.take();
            if too.is_none() {
                return Err(why);
            }
        }
    }

    /// What is in the .zip goes where the system for it looks.
    async fn unpack(&mut self, name: &str) -> Res<Option<Stored>> {
        let zip = self.ctx.find(self.from).await?;
        let all = unzip::look(self.ctx, &zip).await.map_err(|why| why.replace(&path::shown(self.from), name))?;
        let games: Vec<System> = all.iter().filter_map(|e| System::of_file(&e.name)).collect();
        let is_program = all.iter().any(|e| ["exe", "com", "bat"].iter().any(|n| has_ending(&e.name, n)));
        let is_whole = |s: &System| s.can_load(name);
        let pc = System::of_folder("pc");
        // Programs for DOS have files with any ending beside them.
        let is_meant = |h: &System| is_whole(h) || Some(*h) == pc && is_program || all.iter().any(|e| h.can_load(&e.name));
        // One file for each chip, and none of them is a game: whatever a source calls it.
        let cartridge = System::of_folder("neogeo").filter(|_| flyback_games::is_cartridge(all.iter().map(|e| e.name.as_str())));
        let system = match self.told.system.or(cartridge).or(self.hint.filter(is_meant)) {
            Some(system) => Some(system),
            None => match games.iter().find(|s| !s.about().app) {
                Some(first) => {
                    // The same ending may be for two.
                    let all = all.iter().map(|e| systems(&e.name)).find(|s| s.contains(first)).unwrap_or_default();
                    match all.len() {
                        ..2 => Some(*first),
                        _ if is_program => pc,
                        _ => match self.ask_system(name, &all).await? {
                            Some(system) => system,
                            None => return Ok(None),
                        },
                    }
                }
                None if is_program => pc,
                None => games.first().copied(),
            },
        };
        let is_disk = |s: System| all.iter().any(|e| s.can_load(&e.name));
        let Some(system) = system.filter(|s| !is_whole(s) && (is_disk(*s) || Some(*s) != pc)) else {
            // For a system that takes it so, or one that can't do anything with what is in it.
            let to = match system {
                Some(system) => {
                    let folder = folder(system);
                    unzip::way(self.ctx, &folder, &mut String::new()).await?;
                    self.may(path::join(&folder, name)).await?
                }
                None => self.elsewhere(name).await?,
            };
            let Some((to, over)) = to else { return Ok(None) };
            let bytes = self.copy(zip.entry.size, &to, over).await?;
            self.ctx.settle(&to).await?;
            let mut stored = Stored::of(to.clone(), bytes);
            stored.more = match system {
                Some(s) if Some(s) == pc => format!("a program for DOS: hdimage {} makes a disk of it", quote(&to, false)),
                Some(_) => String::new(),
                None => format!("nothing in it is known here: unzip {} unpacks it", quote(&to, false)),
            };
            if system.is_some_and(|s| is_whole(&s)) {
                stored.starts = Some(to);
            }
            return Ok(Some(stored));
        };
        self.pour(&zip, all, system, name).await
    }

    /// The .zip itself.
    async fn copy(&mut self, size: u64, to: &str, over: bool) -> Res<u64> {
        let mut pen = Pen::on(self.ctx, to, over, piece(to)).await;
        let mut at = 0;
        let done = loop {
            match self.ctx.read(self.from, at, 64 << 10).await {
                Ok(some) if some.is_empty() => break if at == size { pen.finish().await } else { Err("a part of it is missing".into()) },
                Ok(some) => {
                    at += some.len() as u64;
                    if let Err(why) = pen.add(&some).await {
                        break Err(why);
                    }
                }
                Err(why) => break Err(why),
            }
        };
        if done.is_err() {
            pen.give_up().await;
        }
        done.map(|()| at)
    }

    async fn pour(&mut self, zip: &crate::work::Found, all: Vec<Entry>, system: System, name: &str) -> Res<Option<Stored>> {
        let sum: u64 = all.iter().map(|e| u64::from(e.size)).sum();
        if all.len() > MOST_FILES {
            return Err(format!("{name}: there are {} files in it, and that is too much", all.len()));
        }
        if sum > LARGE.max(4 * zip.entry.size) && !self.is_sure() && self.front.choose("Unpack", &format!("{name} has {} unpacked. Go on?", text::size(sum)), &["Go on", "No"]).await != Some(0) {
            return Ok(None);
        }
        let several = all.len() > 1;
        let mut folder = folder(system);
        let all = goals(all);
        if several {
            folder = path::join(&folder, &safe(stem(name)));
        }
        let mut made = String::new();
        let is_there = several && self.ctx.look(&folder).await?.is_some();
        let mut sure = self.is_sure();
        if is_there && !sure {
            let words = format!("{} is there already. Replace what is in it?", path::shown(&folder));
            if self.front.choose("Save", &words, &["Replace", "Keep"]).await != Some(0) {
                return Ok(None);
            }
            sure = true;
        }
        let far = Cell::new(0);
        let tells = || format!("unpacks {name}: {} of {}", text::size(far.get()), text::size(sum));
        let (mut bytes, mut told, mut starts) = (0, 0, None::<String>);
        let files = all.len();
        for (i, (entry, to)) in all.into_iter().enumerate() {
            let to = path::join(&folder, &to);
            unzip::way(self.ctx, path::parent(&to), &mut made).await?;
            let over = match self.ctx.look(&to).await? {
                None => false,
                Some(old) if !old.is_folder() && sure => true,
                Some(_) => match self.may(to.clone()).await? {
                    Some((_, over)) => over,
                    None => return Ok(None),
                },
            };
            let mut pen = Pen::on(self.ctx, &to, over, piece(&to)).await;
            let work = async {
                unzip::pour(self.ctx, zip, &entry, &mut pen, &mut bytes, &mut told).await?;
                pen.finish().await
            };
            let done = self.front.watch(&tells, work).await;
            far.set(bytes);
            if !matches!(done, Some(Ok(()))) {
                pen.give_up().await;
            }
            match done {
                None => return Err(format!("stopped: {i} of {files} files are in {}", path::shown(&folder))),
                Some(Err(why)) => return Err(why.replace(&path::shown(self.from), name)),
                Some(Ok(())) => (),
            }
            if system.can_load(&to) && starts.as_ref().is_none_or(|s| to.to_lowercase() < s.to_lowercase()) {
                starts = Some(to.clone());
            }
            if !several {
                folder = to;
            }
        }
        self.ctx.settle(&folder).await?;
        let story = starts.take_if(|_| system.is_text());
        Ok(Some(Stored { path: folder, bytes, files, starts, more: story.map_or(String::new(), |s| begins(&s)) }))
    }
}

/// Where each file goes in its folder. What all of them have in front is left out, and no two get the same name.
fn goals(all: Vec<Entry>) -> Vec<(Entry, String)> {
    let top = all.first().and_then(|e| e.name.split_once('/')).map(|n| format!("{}/", n.0)).filter(|top| all.iter().all(|e| e.name.starts_with(top.as_str()))).unwrap_or_default();
    let mut seen = BTreeSet::new();
    all.into_iter().map(|e| {
        let parts: Vec<String> = e.name[top.len()..].split('/').filter(|p| !p.is_empty()).map(safe).collect();
        let name = if parts.is_empty() { "program".into() } else { parts.join("/") };
        let mut to = name.clone();
        let mut n = 2;
        while !seen.insert(to.to_lowercase()) {
            let (folder, last) = name.rsplit_once('/').unwrap_or(("", &name));
            let last = match last.rsplit_once('.') {
                Some((stem, ending)) => format!("{stem} {n}.{ending}"),
                None => format!("{last} {n}"),
            };
            to = if folder.is_empty() { last } else { format!("{folder}/{last}") };
            n += 1;
        }
        (e, to)
    }).collect()
}

/// Something that `-l` has named, or an address.
enum Named {
    Archive(String, Option<String>),
    Csdb(String),
    File(String),
}

fn named(typed: &str) -> Option<Res<Named>> {
    if let Some(id) = csdb::release(typed).or(typed.strip_prefix("csdb:")) {
        return Some(if csdb::is_id(id) { Ok(Named::Csdb(id.into())) } else { Err(format!("{typed}: CSDb has only numbers")) });
    }
    let item = typed.strip_prefix("archive:").or_else(|| typed.split_once("archive.org/details/").map(|t| t.1.split(['?', '#']).next().unwrap_or_default()));
    if let Some(item) = item {
        let (id, file) = item.split_once('/').map_or((item, None), |(id, file)| (id, Some(file.to_string()).filter(|f| !f.is_empty())));
        return Some(if archive::is_id(id) { Ok(Named::Archive(id.into(), file)) } else { Err(format!("{typed}: the archive has no such names")) });
    }
    typed.contains("://").then(|| Url::parse(typed).map(|url| Named::File(url.to_string())).map_err(|why| format!("{typed}: {why}")))
}

/// How a list names it, for `get`.
fn address(found: &Found, source: &Source) -> String {
    match &found.place {
        Place::File(address) => address.clone(),
        Place::Item(id) => format!("{}:{id}", source.name()),
    }
}

/// By whom, when, how large, and what it says about its rights.
fn about(found: &Found) -> String {
    let size = found.size.map(text::size).unwrap_or_default();
    [&found.by, &found.kind, &found.year, &size, &found.licence].into_iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join(", ")
}

/// The list of one's own sources, made if there is none: then somebody is told first.
async fn sources(ctx: &Ctx) -> Res<(Vec<Source>, Vec<String>, bool)> {
    let text = notes::load(ctx, FILE).await?;
    let is_first = text.is_none();
    let (own, bad) = own::sources(&text.unwrap_or_default());
    Ok(([Source::Archive, Source::Csdb].into_iter().chain(own.into_iter().map(Source::Own)).collect(), bad, is_first))
}

async fn by_words(ctx: &Ctx, told: &Told, source: &Source, words: &str, page: usize, nth: Option<usize>) -> Res<Input> {
    if matches!(source, Source::Csdb) {
        return Err(PEOPLE.into());
    }
    let each = if matches!(source, Source::Archive) { archive::ROWS } else { usize::MAX };
    let page = nth.map_or(page, |n| (n - 1) / each + 1);
    let before = (page - 1).saturating_mul(each);
    let title = source.title();
    let list = Front::Words(ctx).watch(&|| format!("asks {title}"), search(ctx, source, words, page, told.free)).await.unwrap_or_else(|| Ok(List::default()))?;
    if list.found.is_empty() {
        return Err(format!("{title} has nothing for {words}"));
    }
    if let Some(n) = nth {
        let found = list.found.get(n - 1 - before).ok_or_else(|| format!("there are only {}", text::count(before + list.found.len(), "thing")))?;
        return by_found(ctx, told, source, found, None).await;
    }
    let all = list.all.filter(|all| *all > (before + list.found.len()) as u64);
    let full = list.found.iter().enumerate().map(|(i, f)| format!("{:>3}  {}  {}{}", before + i + 1, address(f, source), f.title, Some(about(f)).filter(|a| !a.is_empty()).map_or(String::new(), |a| format!(", {a}")))).collect();
    // The number is enough to load it.
    let mut lines = fit::table(ctx, full, &[Column::Right, Column::Extra(2), Column::Name, Column::Extra(1)], 28, |i| {
        let f = &list.found[i];
        vec![format!("{}", before + i + 1), address(f, source), f.title.clone(), about(f)]
    });
    if let Some(all) = all
        && is_seen(ctx)
    {
        lines.push(format!("There are {all}: -p {} has the next ones", page + 1));
    }
    Ok(say_all(lines))
}

async fn by_found(ctx: &Ctx, told: &Told, source: &Source, found: &Found, file: Option<String>) -> Res<Input> {
    let title = source.title();
    let mut front = Front::Words(ctx);
    let detail = front.watch(&|| format!("asks {title}"), detail(ctx, source, found)).await.unwrap_or_else(|| Ok(Detail::default()))?;
    let encoded = |f: &File| f.address.splitn(6, '/').nth(5).unwrap_or_default().to_string();
    let one = match &file {
        Some(name) => detail.files.iter().find(|f| f.name == *name || encoded(f) == *name || f.name == decoded(name)),
        None => best(&detail.files),
    };
    let Some(one) = one else {
        if detail.files.is_empty() {
            return Err(if detail.shut > 0 { "its files can't be loaded: they are only lent, or shown in a browser".into() } else { "there are no files".into() });
        }
        let which = if file.is_some() { "there is no such file" } else { "it has several files" };
        let names: Vec<String> = detail.files.iter().take(20).map(|f| format!("\n  get {}/{}  {}", address(&detail.about, source), encoded(f), f.size.map(text::size).unwrap_or_default()).trim_end().into()).collect();
        return Err(format!("{which}:{}", names.concat()));
    };
    let hint = hint(source, &detail.about.kind);
    let loaded = Loader { ctx, front: &mut front, told, hint, from: SCRATCH }.load(one).await?;
    let Some(stored) = loaded else { return Ok(none()) };
    let mut lines = vec![stored.says()];
    lines.extend(Some(stored.more).filter(|m| !m.is_empty()));
    // Whoever isn't a person wants to go on with it.
    Ok(say_all(if is_seen(ctx) { lines } else { vec![stored.path] }))
}

/// `get -g`: a file that is here already goes where it belongs.
async fn place(ctx: &Ctx, told: &Told, path: &str) -> Res<Input> {
    let found = ctx.find(path).await?;
    if found.is_folder() {
        return Err(says(path, &Fault::IsAFolder));
    }
    let done = Loader { ctx, front: &mut Front::Words(ctx), told, hint: None, from: path }.bring(&found).await?;
    let Some(stored) = done else { return Ok(none()) };
    ctx.out(Out::Lines([stored.says()].into_iter().chain(Some(stored.more).filter(|m| !m.is_empty())).map(|l| text::line(Ink::Normal, l)).collect()));
    favour(ctx, Favour::Placed(stored.path)).await?;
    if let Some(path) = stored.starts {
        favour(ctx, Favour::Launch(path)).await?;
    }
    Ok(none())
}

pub async fn get(ctx: &Ctx, flags: Flags, words: Vec<Word>) -> Res<Input> {
    let has = |c| flags.iter().any(|f| f.0 == c);
    let value = |c| flags.iter().rfind(|f| f.0 == c).map(|f| f.1.as_str());
    let usage = |why: &str| format!("{why} {}", how_to("get"));
    let number = |c| value(c).map(|n| n.parse::<usize>().ok().filter(|n| (1..=10_000).contains(n)).ok_or_else(|| usage(&format!("{n} is no number for this.")))).transpose();
    let (page, nth) = (number('p')?, number('n')?);
    let system = match value('t') {
        None => None,
        Some(name) => Some(System::of_folder(name).filter(|s| !s.endings().is_empty()).ok_or_else(|| format!("{name}: there is no such system: {}", System::every().filter(|s| !s.endings().is_empty()).map(|s| s.folder()).collect::<Vec<_>>().join(" ")))?),
    };
    let told = Told { free: has('c'), sure: has('f'), system, to: value('o').map(|to| ctx.whole(to)) };
    if let Some(path) = value('g') {
        return place(ctx, &told, &ctx.whole(path)).await.map_err(|why| format!("get: {why}"));
    }
    let (all, bad, is_first) = sources(ctx).await?;
    let words = words.iter().map(|w| w.text.trim()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let wanted = value('s').map(|name| all.iter().position(|s| s.name().eq_ignore_ascii_case(name)).ok_or_else(|| format!("{name}: there is no such source. There are {}", all.iter().map(Source::name).collect::<Vec<_>>().join(", ")))).transpose()?;
    let named = named(&words).transpose()?;
    let is_text = has('l') || nth.is_some() || page.is_some() || told.to.is_some() || !is_seen(ctx) || ctx.sure;
    if !is_text && !matches!(named, Some(Named::Archive(..) | Named::File(_))) {
        let source = if matches!(named, Some(Named::Csdb(_))) { 1 } else { wanted.unwrap_or(0) };
        return page::page(ctx, told, (all, bad), is_first, source, words).await;
    }
    if is_first {
        ctx.out(Out::Lines([text::line(Ink::Bright, FIRST)].into()));
        // If it can't be kept it is said again.
        let _ = notes::save(ctx, FILE, own::NEW.into()).await;
    }
    if words.is_empty() {
        if has('l') && nth.is_none() {
            let named: Vec<[String; 2]> = all.iter().map(|s| if let Source::Own(own) = s { [own.name.clone(), own.place()] } else { [s.name().into(), s.title().into()] }).collect();
            let lines = fit::table(ctx, named.iter().map(|n| n.join("  ")).collect(), &[Column::Left, Column::Words], 20, |i| named[i].to_vec());
            return Ok(say_all(lines.into_iter().chain(bad)));
        }
        return Err(usage("which words?"));
    }
    let done = match named {
        Some(Named::Csdb(_)) => Err(PEOPLE.into()),
        Some(Named::Archive(id, file)) => by_found(ctx, &told, &Source::Archive, &Found { place: Place::Item(id), ..Found::default() }, file).await,
        Some(Named::File(address)) => by_found(ctx, &told, &Source::Archive, &Found { place: Place::File(address), ..Found::default() }, None).await,
        None => by_words(ctx, &told, &all[wanted.unwrap_or(0)], &words, page.unwrap_or(1), nth).await,
    };
    done.map_err(|why| format!("get: {why}"))
}
