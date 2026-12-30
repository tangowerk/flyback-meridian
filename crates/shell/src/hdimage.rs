//! `hdimage`: a DOS game from a folder or a .zip as the hard disk of a PC, from which it starts. DOS comes from another such disk that the person has.

use crate::{
    commands::{Done, May, may_replace, none, piece, say_all},
    path,
    safe::Pen,
    streams::Input,
    text,
    unzip,
    walk::{MOST_FILES, TOO_MANY, Walk, Way},
    work::{Ctx, Found, Res, pause, says},
};
use alloc::{format, string::{String, ToString}, vec::Vec};
use luneo_beam_files::{
    dos_time,
    image::{self, Head, LARGEST, Old, SECTOR, Shape, Tree},
};
use luneo_beam_home::{Kind, Zone};
use luneo_beam_zip as zip;

/// Where the PC's disks are, and the one with DOS.
const GAMES: &str = "/games/pc";
const SYSTEMS: &str = "/roms/pc";
/// Free on it for what a game saves, if nobody says how large it is to be.
const SPARE: u64 = 8 << 20;
/// Bytes until it tells how far it is.
const TELL: u64 = 1 << 20;
/// Programs to choose from in a question.
const CHOICES: usize = 6;
/// Programs that begin so come with many games and don't start one.
const HELPERS: [&str; 9] = ["DOS4GW", "CWSDPMI", "DOSBOX", "SETUP", "SETSND", "SOUND", "INSTALL", "HELP", "README"];
/// Those that do, whatever the game is called.
const STARTERS: [&str; 5] = ["RUN", "START", "PLAY", "GO.", "GAME."];
/// Files that get their names in one turn: each looks at all others.
const NAMES: usize = 16;
/// AUTOEXEC.BAT and CONFIG.SYS aren't larger.
const TEXT: u32 = 32 << 10;

pub struct Wanted {
    pub to: Option<String>,
    pub size: Option<u64>,
    /// The image with DOS.
    pub dos: Option<String>,
    pub run: Option<String>,
    pub sure: bool,
}

/// Where the contents of a file come from.
enum What {
    File(String),
    Zip(zip::Entry),
    /// On the disk with DOS: its first cluster.
    Dos(u32),
    Text(Vec<u8>),
}

struct Dos {
    path: String,
    old: Old,
    table: Vec<u8>,
}

impl Dos {
    async fn exactly(ctx: &Ctx, path: &str, at: u64, len: usize) -> Res<Vec<u8>> {
        let mut all = Vec::new();
        while all.len() < len {
            let more = ctx.read(path, at + all.len() as u64, len - all.len()).await?;
            if more.is_empty() {
                return Err(format!("{}: it ends too early", path::shown(path)));
            }
            all.extend(more);
        }
        Ok(all)
    }

    async fn open(ctx: &Ctx, path: String) -> Res<Self> {
        let useless = |why| format!("hdimage: {} {why}", path::shown(&path));
        let start = Self::exactly(ctx, &path, 0, SECTOR).await?;
        let from = image::partition(&start).map_err(useless)?;
        let boot = Self::exactly(ctx, &path, from, SECTOR).await?;
        let old = Old::new(start, boot, from).map_err(useless)?;
        let (at, len) = old.table();
        let table = Self::exactly(ctx, &path, at, len).await?;
        Ok(Self { path, old, table })
    }

    fn pieces(&self, first: u32, size: Option<u32>) -> Res<Vec<(u64, usize)>> {
        self.old.pieces(&self.table, first, size).ok_or_else(|| format!("{}: is damaged", path::shown(&self.path)))
    }

    async fn whole(&self, ctx: &Ctx, first: u32, size: Option<u32>) -> Res<Vec<u8>> {
        let mut all = Vec::new();
        for (at, len) in self.pieces(first, size)? {
            all.extend(Self::exactly(ctx, &self.path, at, len).await?);
        }
        Ok(all)
    }

    /// All that is on it, in its order: some systems look for their files at the first places.
    async fn copy(&self, ctx: &Ctx, tree: &mut Tree<What>) -> Res<()> {
        let (at, len) = self.old.root();
        let mut folders = Vec::from([(0, Self::exactly(ctx, &self.path, at, len).await?)]);
        while let Some((node, data)) = folders.pop() {
            for (head, first, size) in image::entries(&data) {
                not_too_many(tree)?;
                if head.is_folder() {
                    let new = tree.add(node, head, 0, None);
                    folders.push((new, self.whole(ctx, first, None).await?));
                } else {
                    tree.add(node, head, size, Some(What::Dos(first)));
                }
            }
        }
        Ok(())
    }

    /// The file that DOS runs when it has started, as its CONFIG.SYS says it, and what is in it.
    async fn begins(&self, ctx: &Ctx, tree: &Tree<What>) -> Res<(String, Vec<u8>)> {
        let mut name = String::from("AUTOEXEC.BAT");
        for config in ["FDCONFIG.SYS", "CONFIG.SYS"] {
            let Some(data) = self.small(ctx, tree, config).await? else { continue };
            let words = String::from_utf8_lossy(&data).to_ascii_uppercase();
            if let Some(at) = words.find("/P=").or_else(|| words.find("/P:")) {
                let named = words[at + 3..].split_ascii_whitespace().next().unwrap_or("");
                let last = named.rsplit(['\\', ':']).next().unwrap_or("");
                if tree.find(0, last).is_some() {
                    name = last.into();
                }
            }
            break;
        }
        let data = self.small(ctx, tree, &name).await?;
        Ok((name, data.unwrap_or_default()))
    }

    async fn small(&self, ctx: &Ctx, tree: &Tree<What>, name: &str) -> Res<Option<Vec<u8>>> {
        let Some(i) = tree.find(0, name) else { return Ok(None) };
        match &tree.nodes[i] {
            n if n.size > TEXT => Err(format!("hdimage: {name} on {} is too large", path::shown(&self.path))),
            image::Node { size, what: Some(What::Dos(first)), .. } => Ok(Some(self.whole(ctx, *first, Some(*size)).await?)),
            _ => Ok(None),
        }
    }
}

fn not_too_many(tree: &Tree<What>) -> Res<()> {
    if tree.nodes.len() > MOST_FILES { Err(format!("hdimage: {TOO_MANY}")) } else { Ok(()) }
}

/// The disk with DOS: the one that is named, or the only one that is there.
async fn system(ctx: &Ctx, named: Option<String>) -> Res<Dos> {
    let path = match named {
        Some(path) => ctx.find(&path).await?.path,
        None => {
            let all = if ctx.look(SYSTEMS).await?.is_some_and(|f| f.is_folder()) { ctx.list(SYSTEMS).await? } else { Vec::new() };
            let mut all = all.into_iter().filter(|e| e.kind != Kind::Folder && path::fits("*.img", &e.name));
            match (all.next(), all.next()) {
                (Some(one), None) => path::join(SYSTEMS, &one.name),
                (None, _) => return Err(format!("hdimage: a PC needs DOS, which doesn't come with Beam. Put the image of a hard disk with it (FreeDOS is free) into {SYSTEMS}, or name one with -d")),
                _ => return Err(format!("hdimage: there are several disks in {SYSTEMS}: which one has DOS? Name it with -d")),
            }
        }
    };
    Dos::open(ctx, path).await
}

/// Something for the image: its path within the game, size and time, `None` for a folder.
type Item = (String, u64, u64, Option<What>);

async fn game(ctx: &Ctx, from: &Found) -> Res<Vec<Item>> {
    if !from.is_folder() {
        let now = ctx.now(|w| w.now()).await;
        return Ok(unzip::look(ctx, from).await?.into_iter().map(|e| (e.name.clone(), e.size as u64, now, Some(What::Zip(e)))).collect());
    }
    let (mut all, mut walk) = (Vec::new(), Walk::<String>::new());
    walk.enter(String::new(), ctx.list(&from.path).await?)?;
    while let Some(way) = walk.next() {
        let Way::To(folder, e) = way else { continue };
        let name = if folder.is_empty() { e.name.clone() } else { format!("{folder}/{}", e.name) };
        let whole = path::join(&from.path, &name);
        if all.len() == MOST_FILES {
            return Err(format!("hdimage: {TOO_MANY}"));
        }
        if e.kind == Kind::Folder {
            all.push((name.clone(), 0, e.time, None));
            walk.enter(name, ctx.list(&whole).await?)?;
        } else {
            all.push((name, e.size, e.time, Some(What::File(whole))));
        }
    }
    Ok(all)
}

/// Without what other systems leave behind, and without a folder that everything is in.
fn tidied(mut all: Vec<Item>) -> Vec<Item> {
    all.retain(|i| !i.0.split('/').any(|part| part.starts_with('.') || part == "__MACOSX"));
    while let Some((only, _)) = all.iter().find(|i| i.3.is_some()).and_then(|i| i.0.split_once('/')) {
        let only = format!("{only}/");
        if !all.iter().all(|i| i.0.starts_with(&only) || i.3.is_none() && format!("{}/", i.0) == only) {
            break;
        }
        all.retain(|i| i.0.len() > only.len());
        all.iter_mut().for_each(|i| _ = i.0.drain(..only.len()));
    }
    all
}

fn is_program(name: &str) -> bool {
    ["exe", "com", "bat"].iter().any(|e| name.rsplit_once('.').is_some_and(|(_, ending)| ending.eq_ignore_ascii_case(e)))
}

/// The game's part of the image, while it is made.
struct Game {
    /// In small letters, how a person names the program that is to start.
    named: Option<String>,
    zone: Zone,
    /// By their paths in small letters; the first one has all others.
    folders: Vec<(String, usize)>,
    /// What got another name, for a person.
    names: Vec<String>,
    run: Option<usize>,
}

impl Game {
    fn head(&mut self, tree: &Tree<What>, folder: usize, name: &str, attributes: u8, time: u64) -> Res<Head> {
        let short = tree.name(folder, name).map_err(|f| says(name, &f))?;
        let head = Head { name: short, attributes, time: dos_time(self.zone.local(time)) };
        let text = head.text();
        if !text.eq_ignore_ascii_case(name) {
            self.names.push(format!("{name} is {text} there"));
        }
        Ok(head)
    }

    /// Also the folders that it is in.
    fn add(&mut self, tree: &mut Tree<What>, (name, size, time, what): Item) -> Res<()> {
        let low = name.to_lowercase();
        let mut folder = self.folders[0].1;
        for (i, _) in name.match_indices('/').chain(what.is_none().then_some((name.len(), ""))) {
            let part = name[..i].to_lowercase();
            // Mostly the last one.
            folder = match self.folders.iter().rev().find(|f| f.0 == part) {
                Some(there) => there.1,
                None => {
                    let new = tree.add(folder, self.head(tree, folder, path::name(&name[..i]), 0x10, time)?, 0, None);
                    self.folders.push((part, new));
                    new
                }
            };
        }
        if what.is_some() {
            let size = u32::try_from(size).map_err(|_| format!("hdimage: {name} is too large for DOS"))?;
            let new = tree.add(folder, self.head(tree, folder, path::name(&name), 0x20, time)?, size, what);
            if is_program(&low) && self.named.as_ref().is_some_and(|n| low == *n || low[..low.len() - 4] == **n) {
                self.run = Some(new);
            }
        }
        not_too_many(tree)
    }

    /// Which file starts the game: the one that is named, the only one, or what a person says.
    async fn starts(&mut self, ctx: &Ctx, tree: &Tree<What>, title: &str) -> Res<()> {
        if let Some(named) = &self.named {
            return if self.run.is_some() { Ok(()) } else { Err(format!("hdimage: {named} isn't a program in it: .exe, .com or .bat")) };
        }
        let top = self.folders[0].1;
        let mut some = programs(tree, &|folder| folder == top, title);
        if some.is_empty() {
            some = programs(tree, &|folder| folder >= top, title);
        }
        if some.len() > 1 {
            if ctx.sure {
                return Ok(());
            }
            some.truncate(CHOICES);
            let names: Vec<&str> = some.iter().map(|s| &s.1[..]).chain(["None"]).collect();
            let n = ctx.ask("Which one starts the game?".into(), &names).await;
            some = some.into_iter().skip(n).collect();
        }
        self.run = some.first().map(|s| s.0);
        Ok(())
    }
}

/// Those in these folders that may start the game, the likely ones first.
fn programs(tree: &Tree<What>, is_in: &dyn Fn(usize) -> bool, title: &str) -> Vec<(usize, String)> {
    let title = title.to_ascii_uppercase();
    let (mut likely, mut others) = (Vec::new(), Vec::new());
    for (i, n) in tree.nodes.iter().enumerate().filter(|(_, n)| is_in(n.folder) && n.what.is_some()) {
        let name = n.head.text();
        let begins = |with: &[&str]| with.iter().any(|w| name.starts_with(w));
        if !is_program(&name) || begins(&HELPERS) {
            continue;
        }
        let of_title = title.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w.len() > 2 && name.starts_with(&w[..3]));
        if of_title || begins(&STARTERS) { &mut likely } else { &mut others }.push((i, name));
    }
    likely.extend(others);
    likely
}

/// At the end of what DOS does by itself.
fn begin_with(mut lines: Vec<u8>, folder: &str, program: Option<&str>) -> Vec<u8> {
    let end = lines.iter().position(|b| *b == 0x1A).unwrap_or(lines.len());
    lines.truncate(end);
    lines.extend(format!("\r\nC:\r\nCD {folder}\r\n").bytes());
    if let Some(program) = program {
        let call = if program.ends_with(".BAT") { "CALL " } else { "" };
        lines.extend(format!("{call}{program}\r\n").bytes());
    }
    lines
}

/// Why it has no place.
fn too_much(tree: &mut Tree<What>, from: &str, wanted: Option<u64>, contents: u64) -> String {
    match tree.lay(None, 0) {
        // As large as it has to be at least.
        Some(least) => format!("hdimage: {} doesn't fit into {}: give it more, -s {}M", path::shown(from), text::size(wanted.unwrap_or(LARGEST)), least.size().div_ceil(1 << 20) + 1),
        None => format!("hdimage: too much for a disk that DOS starts from: {} with DOS, and {} is the most", text::size(contents), text::size(LARGEST)),
    }
}

pub async fn hdimage(ctx: &Ctx, from: &Found, wanted: Wanted) -> Res<Input> {
    let base = path::name(&from.path);
    if !from.is_folder() && !path::fits("*.zip", base) {
        return Err(format!("hdimage: {} is neither a folder nor a .zip", path::shown(&from.path)));
    }
    let stem = if from.is_folder() { base } else { &base[..base.len() - 4] };
    if stem.is_empty() {
        return Err("hdimage: the folder of one game, not all there is".into());
    }
    let to = wanted.to.unwrap_or_else(|| path::join(GAMES, &format!("{stem}.img")));
    if from.is_folder() && path::inside(&to, &from.path).is_some() {
        return Err(format!("{}: can't go into itself", path::shown(&to)));
    }
    let dos = system(ctx, wanted.dos).await?;
    let mut tree = Tree::default();
    dos.copy(ctx, &mut tree).await?;

    let (zone, now) = ctx.now(|w| (w.zone(), w.now())).await;
    let mut it = Game { named: wanted.run.map(|r| r.replace('\\', "/").to_lowercase()), zone, folders: Vec::new(), names: Vec::new(), run: None };
    // Nobody types all of `Game, The (1990)` there.
    let folder: String = stem.chars().filter(char::is_ascii_alphanumeric).take(8).collect();
    let h = it.head(&tree, 0, if folder.is_empty() { "GAME" } else { &folder }, 0x10, now)?;
    let label = h.name;
    let top = tree.add(0, h, 0, None);
    it.folders.push((String::new(), top));
    for (i, item) in tidied(game(ctx, from).await?).into_iter().enumerate() {
        it.add(&mut tree, item)?;
        if i % NAMES == 0 {
            pause().await;
        }
    }
    if tree.nodes.len() == top + 1 {
        return Err(format!("{}: is empty", path::shown(&from.path)));
    }

    it.starts(ctx, &tree, stem).await?;
    let (auto, lines) = dos.begins(ctx, &tree).await?;
    let program = it.run.map(|i| tree.nodes[i].head.text());
    let lines = begin_with(lines, &tree.path(it.run.map_or(top, |i| tree.nodes[i].folder)), program.as_deref());
    let i = match tree.find(0, &auto) {
        Some(i) => i,
        None => {
            let h = it.head(&tree, 0, &auto, 0x20, now)?;
            tree.add(0, h, 0, None)
        }
    };
    (tree.nodes[i].size, tree.nodes[i].what) = (lines.len() as u32, Some(What::Text(lines)));

    let contents = tree.nodes.iter().map(|n| n.size as u64).sum::<u64>();
    let Some(shape) = tree.lay(wanted.size, SPARE.max(contents / 4)) else {
        return Err(too_much(&mut tree, &from.path, wanted.size, contents));
    };
    let folder = path::parent(&to);
    for part in [path::parent(folder), folder] {
        if folder == GAMES && ctx.look(part).await?.is_none() {
            ctx.make_folder(part).await.map_err(|f| says(part, &f))?;
        }
    }
    let (to, over) = match may_replace(ctx, &to, false, &mut Done { all: wanted.sure || ctx.sure, ..Done::default() }).await? {
        May::Keep => return Ok(none()),
        May::Make => (to, false),
        May::Replace(old) => (old.path, true),
    };
    let p = to.clone();
    let free = ctx.world(move |w| w.room(path::parent(&p))).await.map_err(|f| says(&to, &f))?.free;
    if free < shape.size() {
        return Err(format!("{}: needs {}, there is room for {}", path::shown(&to), text::size(shape.size()), text::size(free)));
    }

    let mut pen = Pen::on(ctx, &to, over, piece(&to)).await;
    let begin = tree.begin(&shape, &dos.old, now as u32, &label);
    let mut result = write(ctx, &tree, &shape, begin, (from, &dos), &mut pen).await;
    if result.is_ok() {
        result = pen.finish().await;
    }
    if result.is_err() {
        pen.give_up().await;
    }
    result?;
    ctx.settle(&to).await?;
    if ctx.sure {
        return Ok(none());
    }
    let does = program.map_or("DOS starts, and nothing by itself: choose with -r which program does".to_string(), |p| format!("starts {p}"));
    it.names.push(format!("{}, {} with {} free, {does}", path::name(&to), text::size(shape.size()), text::size(shape.free())));
    Ok(say_all(it.names))
}

async fn write(ctx: &Ctx, tree: &Tree<What>, shape: &Shape, begin: Vec<u8>, (from, dos): (&Found, &Dos), pen: &mut Pen) -> Res<()> {
    let size = shape.size();
    let mut at = begin.len() as u64;
    let mut told = 0;
    pen.add(&begin).await?;
    drop(begin);
    for (i, n) in tree.nodes.iter().enumerate().skip(1) {
        let before = at;
        match &n.what {
            None => {
                let data = tree.folder(i);
                pen.add(&data).await?;
                at += data.len() as u64;
            }
            Some(What::Text(data)) => {
                pen.add(data).await?;
                at += data.len() as u64;
            }
            Some(What::Zip(e)) => {
                unzip::pour(ctx, from, e, pen, &mut at, &mut told).await?;
            }
            Some(What::File(path)) => {
                let end = at + n.size as u64;
                while at < end {
                    let data = ctx.read(path, at - before, piece(path).min((end - at) as usize)).await?;
                    if data.is_empty() {
                        break;
                    }
                    pen.add(&data).await?;
                    at += data.len() as u64;
                    tell(ctx, at, size, &mut told);
                }
            }
            Some(What::Dos(first)) => {
                for (mut from, len) in dos.pieces(*first, Some(n.size))? {
                    let end = from + len as u64;
                    while from < end {
                        let data = Dos::exactly(ctx, &dos.path, from, piece(&dos.path).min((end - from) as usize)).await?;
                        pen.add(&data).await?;
                        from += data.len() as u64;
                        at += data.len() as u64;
                    }
                }
            }
        }
        // Somebody has changed it meanwhile, and all behind it would be at a wrong place.
        if n.what.is_some() && at - before != n.size as u64 {
            return Err(format!("hdimage: {} has another size than before", n.head.text()));
        }
        let rest = (at - before).next_multiple_of(shape.cluster() as u64) - (at - before);
        pen.zeros(rest).await?;
        at += rest;
        tell(ctx, at, size, &mut told);
    }
    while at < size {
        let len = (size - at).min(TELL);
        pen.zeros(len).await?;
        at += len;
        tell(ctx, at, size, &mut told);
    }
    Ok(())
}

fn tell(ctx: &Ctx, at: u64, size: u64, told: &mut u64) {
    if at >= *told + TELL {
        *told = at;
        ctx.status(format!("{} of {}", text::size(at), text::size(size)));
    }
}
