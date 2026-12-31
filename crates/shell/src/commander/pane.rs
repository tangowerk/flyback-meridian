//! One of the two lists: what is in a folder, in which order, what is marked and where the bar stands. A folder may have thousands of files, so
//! whatever looks at all of them does it in pieces.

use super::jobs::{Member, Side, Sum, look_into};
use crate::{
    commands::is_script,
    path,
    work::{Ctx, Found, Res, pause, says},
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use core::{
    mem::replace,
    ops::Range,
    task::{Context, Poll},
};
use luneo_beam_home::{Entry, Fault, Kind, Room};

/// Names that are looked at in one turn.
const AT_ONCE: usize = 600;
/// Names that are forgotten in one turn.
const FORGOTTEN: usize = 2000;
/// The row that leads to the folder above.
pub const UP: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Name,
    Size,
    Date,
    Kind,
}

impl Sort {
    pub const ALL: [(Self, &'static str); 4] = [(Self::Name, "name"), (Self::Size, "size"), (Self::Date, "date"), (Self::Kind, "kind")];
}

/// Where a pane is.
#[derive(Clone, Debug)]
pub struct Spot {
    pub folder: String,
    pub inside: Option<Rc<Archive>>,
}

/// The inside of an archive.
#[derive(Debug)]
pub struct Archive {
    pub file: Found,
    pub is_tar: bool,
    pub all: Rc<Vec<Member>>,
    /// The folder in it, `a/b/`, or nothing.
    pub base: String,
}

impl Spot {
    pub fn on(folder: impl Into<String>) -> Self {
        Self { folder: folder.into(), inside: None }
    }

    /// As a person reads it.
    pub fn shown(&self) -> String {
        match &self.inside {
            None => path::shown(&self.folder),
            Some(a) => path::shown(&path::join(&a.file.path, a.base.trim_end_matches('/'))).trim_end_matches('/').into(),
        }
    }

    pub fn is_same(&self, other: &Self) -> bool {
        let base = |s: &Self| s.inside.as_ref().map(|a| (a.file.path.clone(), a.base.clone()));
        path::same(&self.folder, &other.folder) && base(self) == base(other)
    }

    /// The folder above, and the name in it that this one has. `None`: there is nothing above.
    pub fn above(&self) -> Option<(Self, String)> {
        let Some(a) = &self.inside else {
            return (self.folder != "/").then(|| (Self::on(path::parent(&self.folder)), path::name(&self.folder).into()));
        };
        let base = a.base.trim_end_matches('/');
        if base.is_empty() {
            return Some((Self::on(self.folder.clone()), a.file.entry.name.clone()));
        }
        let (above, name) = base.rsplit_once('/').map_or(("", base), |(above, name)| (&base[..above.len() + 1], name));
        Some((self.within(a, above.into()), name.into()))
    }

    fn within(&self, a: &Archive, base: String) -> Self {
        Self { folder: self.folder.clone(), inside: Some(Rc::new(Archive { file: a.file.clone(), is_tar: a.is_tar, all: a.all.clone(), base })) }
    }

    /// The folder of this name in it.
    pub fn below(&self, name: &str) -> Self {
        match &self.inside {
            None => Self::on(path::join(&self.folder, name)),
            Some(a) => self.within(a, alloc::format!("{}{name}/", a.base)),
        }
    }
}

/// What a listing brings: where that is in the end, and all in it.
type Listed = Res<(Spot, Vec<Entry>)>;

/// On which name the bar is to stand.
#[derive(Clone, Debug)]
enum To {
    Name(String),
    Index(u32),
    /// On the first one that isn't the folder above.
    First,
}

/// The order on its way.
struct Build {
    at: usize,
    /// Folders before files, then by the key, then as they came.
    set: BTreeSet<(bool, u64, u32)>,
    to: To,
    found: Option<u32>,
    /// Names that were marked, if these are other entries than before.
    marks: Option<BTreeSet<String>>,
    marked: Vec<bool>,
}

pub struct Pane {
    pub spot: Spot,
    pub all: Vec<Entry>,
    /// Places in `all`, as they are shown; [`UP`] is the way to the folder above.
    pub view: Vec<u32>,
    pub cursor: usize,
    pub top: usize,
    pub marks: Vec<bool>,
    /// How many are marked, and their bytes.
    pub marked: Sum,
    pub filter: String,
    pub sort: Sort,
    pub reversed: bool,
    pub room: Option<Room>,
    /// Why there is nothing to be seen.
    pub trouble: Option<String>,
    listing: Option<(Side<Listed>, To)>,
    asking: Option<Side<Option<Room>>>,
    /// What was listed, until it is in order.
    next: Option<(Spot, Vec<Entry>)>,
    build: Option<Build>,
    old: Vec<Vec<Entry>>,
    /// Up to here folders were looked for that are still to be counted.
    pub counted: usize,
}

impl Pane {
    pub fn new(ctx: &Ctx, spot: Spot, sort: Sort, reversed: bool) -> Self {
        let mut pane = Self {
            spot: spot.clone(),
            all: Vec::new(),
            view: Vec::new(),
            cursor: 0,
            top: 0,
            marks: Vec::new(),
            marked: Sum::default(),
            filter: String::new(),
            sort,
            reversed,
            room: None,
            trouble: None,
            listing: None,
            asking: None,
            next: None,
            build: None,
            old: Vec::new(),
            counted: 0,
        };
        pane.go(ctx, spot, None);
        pane
    }

    /// Goes there. `name`: this one has the bar then.
    pub fn go(&mut self, ctx: &Ctx, spot: Spot, name: Option<String>) {
        let climbs = name.is_some() || self.all.is_empty();
        let side = Side::new(ctx, |ctx| list(ctx, spot, climbs));
        self.listing = Some((side, name.map_or(To::First, To::Name)));
    }

    /// Reads the same folder once more. What is marked stays so, and the bar where it is.
    pub fn reload(&mut self, ctx: &Ctx, name: Option<String>) {
        if self.listing.is_none() || name.is_some() {
            let name = name.or_else(|| self.entry().map(|e| e.name.clone()));
            let to = name.map_or(To::Index(UP), To::Name);
            let spot = self.spot.clone();
            self.listing = Some((Side::new(ctx, |ctx| list(ctx, spot, true)), to));
        }
    }

    /// Stays where it is.
    pub fn give_up(&mut self) -> bool {
        self.listing.take().is_some()
    }

    /// It isn't known yet what will be on the screen.
    pub fn is_busy(&self) -> bool {
        self.listing.is_some() || self.build.is_some()
    }

    /// Puts all of it in order anew. `first`: the bar goes to the first one.
    pub fn arrange(&mut self, first: bool) {
        let to = match (first, self.view.get(self.cursor)) {
            (false, Some(i)) => To::Index(*i),
            _ => To::First,
        };
        // One that is on its way knows better where the bar goes.
        let old = self.build.take();
        let (to, marks) = old.map_or((to, None), |b| (if first { To::First } else { b.to }, b.marks));
        self.build = Some(Build { at: 0, set: BTreeSet::new(), to, found: None, marks, marked: Vec::new() });
    }

    /// True: something is to be seen that wasn't before.
    pub fn turn(&mut self, ctx: &Ctx, context: &mut Context, hidden: bool, sums: &BTreeMap<String, Sum>) -> bool {
        if let Some(last) = self.old.last_mut() {
            last.truncate(last.len().saturating_sub(FORGOTTEN));
            if last.is_empty() {
                self.old.pop();
            }
        }
        if let Some((side, _)) = &mut self.listing
            && let Poll::Ready(result) = side.turn(ctx, context)
            && let Some((_, to)) = self.listing.take()
        {
            match result {
                Ok((spot, all)) => {
                    let stays = spot.is_same(&self.spot);
                    let marks = if stays && self.marked.files > 0 { self.marked_names() } else { BTreeSet::new() };
                    if !stays {
                        self.filter.clear();
                        self.room = None;
                    }
                    self.trouble = None;
                    self.asking = spot.inside.is_none().then(|| Side::new(ctx, |ctx| room(ctx, spot.folder.clone())));
                    self.next = Some((spot, all));
                    self.build = Some(Build { at: 0, set: BTreeSet::new(), to, found: None, marks: Some(marks), marked: Vec::new() });
                }
                Err(why) => self.trouble = Some(why),
            }
            return true;
        }
        if let Some(side) = &mut self.asking
            && let Poll::Ready(room) = side.turn(ctx, context)
        {
            (self.room, self.asking) = (room, None);
            return true;
        }
        self.build(hidden, sums)
    }

    fn build(&mut self, hidden: bool, sums: &BTreeMap<String, Sum>) -> bool {
        let Some(b) = &mut self.build else { return false };
        let (spot, all) = self.next.as_ref().map_or((&self.spot, &self.all), |(spot, all)| (spot, all));
        let word: String = self.filter.chars().map(path::low).collect();
        let mut low = String::new();
        let end = all.len().min(b.at + AT_ONCE);
        for (i, e) in all.iter().enumerate().take(end).skip(b.at) {
            if let Some(marks) = &b.marks {
                b.marked.push(!marks.is_empty() && marks.contains(&e.name));
            }
            if !hidden && spot.inside.is_none() && path::is_aside(&spot.folder, &e.name) {
                continue;
            }
            if !word.is_empty() {
                low.clear();
                low.extend(e.name.chars().map(path::low));
                if !low.contains(&word) {
                    continue;
                }
            }
            let is_it = match &b.to {
                To::Name(name) => path::same(name, &e.name),
                To::Index(n) => *n == i as u32,
                To::First => false,
            };
            if is_it {
                b.found = Some(i as u32);
            }
            let is_folder = e.kind == Kind::Folder;
            let key = match self.sort {
                Sort::Name => i as u64,
                Sort::Size if is_folder => !sums.get(&path::join(&spot.folder, &e.name)).map_or(0, |s| s.bytes),
                Sort::Size => !e.size,
                Sort::Date => !e.time,
                Sort::Kind => ending(&e.name),
            };
            b.set.insert((!is_folder, if self.reversed { !key } else { key }, i as u32));
        }
        b.at = end;
        if end < all.len() {
            return false;
        }
        let Some(b) = self.build.take() else { return false };
        let stays = self.next.as_ref().is_none_or(|(spot, _)| spot.is_same(&self.spot));
        if let Some((spot, all)) = self.next.take() {
            self.spot = spot;
            self.old.push(replace(&mut self.all, all));
        }
        let has_up = self.spot.above().is_some();
        self.view = has_up.then_some(UP).into_iter().chain(b.set.iter().map(|k| k.2)).collect();
        if b.marks.is_some() {
            self.marks = b.marked;
            self.sum_up();
        }
        let at = match (b.found, &b.to) {
            (Some(i), _) => self.view.iter().position(|v| *v == i),
            // What had the bar is gone: whatever is in its place now.
            (None, To::Name(_) | To::Index(_)) if stays => Some(self.cursor),
            _ => None,
        };
        self.cursor = at.unwrap_or(has_up as usize).min(self.view.len().saturating_sub(1));
        if !stays {
            self.top = 0;
        }
        self.counted = 0;
        true
    }

    fn marked_names(&self) -> BTreeSet<String> {
        self.all.iter().zip(&self.marks).filter(|(_, m)| **m).map(|(e, _)| e.name.clone()).collect()
    }

    pub fn sum_up(&mut self) {
        self.marked = Sum::default();
        for e in self.all.iter().zip(&self.marks).filter(|(_, m)| **m).map(|(e, _)| e) {
            self.marked.files += 1;
            self.marked.bytes += if e.kind == Kind::Folder { 0 } else { e.size };
        }
    }

    pub fn entry_at(&self, row: usize) -> Option<&Entry> {
        self.all.get(*self.view.get(row)? as usize)
    }

    /// Where the bar is. `None`: on the way up, or there is nothing.
    pub fn entry(&self) -> Option<&Entry> {
        self.entry_at(self.cursor)
    }

    pub fn path_of(&self, e: &Entry) -> String {
        path::join(&self.spot.folder, &e.name)
    }

    /// What is marked, or else what has the bar.
    pub fn chosen(&self) -> impl Iterator<Item = &Entry> {
        let one = if self.marked.files == 0 { self.entry() } else { None };
        one.into_iter().chain(self.all.iter().zip(&self.marks).filter(|(_, m)| **m).map(|(e, _)| e))
    }

    /// Some of them, as there may be thousands: those that are marked in this part of all, or with the first part the one that has the bar.
    pub fn chosen_in(&self, some: Range<usize>, to: &mut Vec<Found>) {
        let found = |e: &Entry| Found::new(self.path_of(e), e.clone());
        if self.marked.files == 0 {
            return to.extend(self.entry().filter(|_| some.start == 0).map(found));
        }
        to.extend(self.all.iter().zip(&self.marks).take(some.end).skip(some.start).filter(|(_, m)| **m).map(|(e, _)| found(e)));
    }

    pub fn mark(&mut self, row: usize, on: Option<bool>) {
        let Some(e) = self.entry_at(row) else { return };
        let size = if e.kind == Kind::Folder { 0 } else { e.size };
        let i = self.view[row] as usize;
        let Some(mark) = self.marks.get_mut(i) else { return };
        let new = on.unwrap_or(!*mark);
        if replace(mark, new) != new {
            let m = &mut self.marked;
            (m.files, m.bytes) = if new { (m.files + 1, m.bytes + size) } else { (m.files.saturating_sub(1), m.bytes.saturating_sub(size)) };
        }
    }

    /// Of those that are shown: marks them, takes the marks away, or turns them round. `fits` says whether one is meant.
    /// Only `some` of the rows, as there may be thousands; `sum_up` when all had their turn.
    pub fn mark_all(&mut self, some: Range<usize>, how: Option<bool>, fits: impl Fn(&Entry) -> bool) {
        for i in self.view.iter().take(some.end).skip(some.start).map(|i| *i as usize) {
            if let (Some(e), Some(mark)) = (self.all.get(i), self.marks.get_mut(i))
                && fits(e)
            {
                *mark = how.unwrap_or(!*mark);
            }
        }
    }

    pub fn unmark(&mut self) {
        self.marks = vec![false; self.all.len()];
        self.marked = Sum::default();
    }

    /// Moves the bar. `rows`: so many are in sight.
    pub fn step(&mut self, by: isize, rows: usize) {
        self.cursor = self.cursor.saturating_add_signed(by).min(self.view.len().saturating_sub(1));
        self.follow(rows);
    }

    /// The bar stays in sight.
    pub fn follow(&mut self, rows: usize) {
        let most = self.view.len().saturating_sub(rows);
        self.top = self.top.min(self.cursor).max((self.cursor + 1).saturating_sub(rows)).min(most);
    }
}

/// The first letters behind the last dot, as a number.
fn ending(name: &str) -> u64 {
    let ending = name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()).map_or("", |(_, e)| e);
    let mut bytes = [0; 8];
    ending.bytes().zip(&mut bytes).for_each(|(e, b)| *b = e.to_ascii_lowercase());
    u64::from_be_bytes(bytes)
}

async fn room(ctx: Ctx, folder: String) -> Option<Room> {
    ctx.world(move |w| w.room(&folder)).await.ok()
}

/// What is in it. `climbs`: if it isn't there any more, the next one above that is.
async fn list(ctx: Ctx, mut spot: Spot, climbs: bool) -> Listed {
    if let Some(archive) = spot.inside.clone() {
        let all = within(&archive).await;
        return Ok((spot, all));
    }
    loop {
        let found = ctx.look(&spot.folder).await;
        match found {
            // An archive that somebody has typed the path of.
            Ok(Some(f)) if !f.is_folder() => {
                let Some(is_tar) = super::jobs::is_archive(&f.path) else { return Err(alloc::format!("{}: isn't a folder", path::shown(&f.path))) };
                let all = Rc::new(look_into(&ctx, &f, is_tar).await?);
                let archive = Rc::new(Archive { file: f.clone(), is_tar, all, base: String::new() });
                let all = within(&archive).await;
                return Ok((Spot { folder: path::parent(&f.path).into(), inside: Some(archive) }, all));
            }
            Ok(Some(f)) => {
                let all = ctx.list(&f.path).await?;
                return Ok((Spot::on(f.path), all));
            }
            _ if climbs && spot.folder != "/" => spot.folder = path::parent(&spot.folder).to_string(),
            Err(why) => return Err(why),
            Ok(None) => return Err(says(&spot.folder, &Fault::NotFound)),
        }
    }
}

/// The names in the folder of an archive, in order. Not every archive names its folders.
async fn within(a: &Archive) -> Vec<Entry> {
    let mut all: BTreeMap<(bool, String), Entry> = BTreeMap::new();
    for (i, m) in a.all.iter().enumerate() {
        if i % AT_ONCE == AT_ONCE - 1 {
            pause().await;
        }
        let Some(rest) = m.name.strip_prefix(&*a.base).filter(|r| !r.is_empty()) else { continue };
        let (name, is_folder) = rest.split_once('/').map_or((rest, m.is_folder), |(folder, _)| (folder, true));
        if name.is_empty() {
            continue;
        }
        let new = Entry { name: name.into(), kind: if is_folder { Kind::Folder } else { Kind::File }, size: if is_folder { 0 } else { m.size }, time: m.time };
        all.entry((!is_folder, name.chars().map(path::low).collect())).or_insert(new);
    }
    all.into_values().collect()
}

/// What a name is, for its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Folder,
    Game,
    Media,
    Script,
    Archive,
    Other,
}

const MEDIA: [&str; 13] = ["png", "jpg", "jpeg", "gif", "bmp", "webp", "mp3", "wav", "ogg", "flac", "mod", "xm", "sid"];

pub fn kind(e: &Entry) -> Look {
    let is_media = || MEDIA.iter().any(|m| luneo_beam_systems::has_ending(&e.name, m));
    match e.kind {
        Kind::Folder => Look::Folder,
        _ if is_media() => Look::Media,
        Kind::Game | Kind::State => Look::Game,
        _ if is_script(&e.name) => Look::Script,
        _ if super::jobs::is_archive(&e.name).is_some() => Look::Archive,
        _ => Look::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_and_down() {
        assert!(Spot::on("/").above().is_none());
        let (above, name) = Spot::on("/games/c64").above().unwrap();
        assert_eq!((above.folder, name), ("/games".into(), "c64".into()));
        let file = Found::new("/home/a.zip".into(), Entry { name: "a.zip".into(), kind: Kind::File, size: 1, time: 0 });
        let inside = Spot { folder: "/home".into(), inside: Some(Rc::new(Archive { file, is_tar: false, all: Rc::default(), base: String::new() })) };
        let deep = inside.below("x").below("y");
        assert_eq!((inside.shown(), deep.shown()), ("~/a.zip".into(), "~/a.zip/x/y".into()));
        let (x, name) = deep.above().unwrap();
        assert_eq!((x.shown(), name, x.is_same(&inside.below("x"))), ("~/a.zip/x".into(), "y".into(), true));
        let (top, name) = x.above().unwrap();
        assert_eq!((top.shown(), name), ("~/a.zip".into(), "x".into()));
        let (out, name) = top.above().unwrap();
        assert_eq!((out.shown(), name, out.inside.is_none()), ("~".into(), "a.zip".into(), true));
    }

    #[test]
    fn endings_have_an_order() {
        assert!(ending("a.crt") < ending("b.D64") && ending("a.d64") == ending("z.D64") && ending("a") < ending("a.a") && ending(".hidden") == 0);
    }
}
