//! The commands.

use crate::{
    parse::{self, Said, Word},
    path,
    streams::{self, By, Files, Fixed, From, Grep, Head, Hex, Input, Sort, Tail},
    text,
    work::{Ctx, Found, Out, Res, Target, Thing, pause, says},
};
use alloc::{format, string::String, vec, vec::Vec};
use luneo_beam_home::{Fault, Ink, Kind, Line, Setting};

/// Name, how it is typed, what it does (short: the list has to fit into 40 columns).
pub const COMMANDS: &[(&str, &str, &str)] = &[
    ("ls", "ls [-l] [folder ...]", "what is in a folder"),
    ("cd", "cd [folder]", "go to a folder"),
    ("pwd", "pwd", "where you are"),
    ("cat", "cat file ...", "show a text"),
    ("edit", "edit file", "write a text"),
    ("hex", "hex file", "show the bytes of a file"),
    ("head", "head [lines] [file]", "only the first lines"),
    ("tail", "tail [lines] [file]", "only the last lines"),
    ("from", "from line|$address [file]", "from a line or address on"),
    ("grep", "grep [-v] text [file ...]", "only lines with this text"),
    ("sort", "sort [-r] [name|size|time] [file]", "in order"),
    ("wc", "wc [file ...]", "count lines and words"),
    ("echo", "echo text", "say something"),
    ("cp", "cp from ... to", "copy files and folders"),
    ("mv", "mv from ... to", "move or rename"),
    ("rm", "rm [-r] [-f] name ...", "remove; folders with -r"),
    ("mkdir", "mkdir folder ...", "make a folder"),
    ("df", "df [folder]", "how much room is left"),
    ("run", "run game", "start a game or a state"),
    ("go", "go", "go on with a frozen game"),
    ("stop", "stop", "end a game, keep its state"),
    ("set", "set [name [value]]", "volume and the like"),
    ("date", "date", "what time it is"),
    ("clear", "clear", "empty the screen"),
    ("help", "help [command]", "this list"),
];

/// Where games are looked for that are not in the folder one is in.
const GAMES: &str = "/games";
const ERASE: &[&str] = &["Remove", "Keep"];

struct Args {
    command: &'static str,
    words: Vec<Word>,
}

impl Args {
    /// Takes the options out; only those in `known` are allowed.
    fn options(&mut self, known: &str) -> Res<String> {
        let is_option = |w: &Word| !w.quoted && w.text.len() > 1 && w.text.starts_with('-') && text::number(&w.text[1..]).is_none();
        let options: String = self.words.extract_if(.., |w| is_option(w)).map(|w| w.text[1..].into()).collect::<Vec<String>>().concat();
        match options.chars().find(|c| !known.contains(*c)) {
            Some(c) => Err(format!("{}: there is no -{c}. {}", self.command, self.usage())),
            None => Ok(options),
        }
    }

    fn usage(&self) -> String {
        usage(self.command)
    }

    fn at_most(&self, n: usize) -> Res<()> {
        if self.words.len() > n { Err(format!("{}: too many words. {}", self.command, self.usage())) } else { Ok(()) }
    }

    /// A number in front (also as `-3`), as `head 3 file` has it.
    fn number(&mut self) -> Option<u64> {
        let word = self.words.first().filter(|w| !w.quoted)?;
        let n = text::number(word.text.strip_prefix('-').unwrap_or(&word.text))?;
        self.words.remove(0);
        Some(n)
    }
}

fn usage(command: &str) -> String {
    let known = COMMANDS.iter().find(|c| c.0 == command);
    known.map_or(String::new(), |c| format!("Use: {}", c.1))
}

pub async fn run(ctx: Ctx, line: String) -> Res<()> {
    match parse::parse(&line)? {
        Said::Nothing => Ok(()),
        Said::Assign { name, value } => assign(&ctx, &name, &value).await,
        Said::Pipe { stages, into } => {
            let mut stream: Option<Input> = None;
            let mut nothing = "";
            for words in stages {
                nothing = match words[0].text.as_str() {
                    w if path::same(w, "grep") => "nothing found",
                    w if path::same(w, "ls") => "empty",
                    _ => "",
                };
                stream = Some(stage(&ctx, words, stream).await?);
            }
            let Some(stream) = stream else { return Ok(()) };
            match into {
                Some((file, append)) => streams::store(&ctx, stream, &file, append).await,
                None => streams::show(&ctx, stream, nothing).await,
            }
        }
    }
}

fn none() -> Input {
    Fixed::of([])
}

fn say(words: impl Into<String>) -> Input {
    Fixed::row(text::line(Ink::Normal, words))
}

async fn stage(ctx: &Ctx, mut words: Vec<Word>, input: Option<Input>) -> Res<Input> {
    let first = words.remove(0);
    let known = COMMANDS.iter().map(|c| c.0).find(|c| path::same(c, &first.text));
    let command = match known {
        Some(c) => c,
        None => {
            let name = first.text.clone();
            if let Some(name) = ctx.now(move |w| setting_name(w.settings(), &name)).await {
                return setting(ctx, name, &words).await;
            }
            // A path alone does what choosing the thing would do.
            let found = ctx.look(&ctx.whole(&first.text)).await.ok().flatten().filter(|_| words.is_empty() && input.is_none());
            let command = match found.as_ref().map(|f| f.entry.kind) {
                None => return Err(format!("{}: no such command. help shows them all", first.text)),
                Some(Kind::Folder) => "ls",
                Some(Kind::Game | Kind::State) => "run",
                Some(Kind::File | Kind::Value) => "cat",
            };
            words.push(Word { quoted: true, ..first });
            command
        }
    };
    let mut args = Args { command, words };
    match command {
        "ls" => ls(ctx, args).await,
        "cd" => cd(ctx, args).await,
        "pwd" => Ok(say(ctx.folder.clone())),
        "cat" => {
            args.options("")?;
            read_from(ctx, &args, input).await
        }
        "edit" => {
            args.options("")?;
            args.at_most(1)?;
            let name = args.words.first().ok_or_else(|| format!("edit: which file? {}", args.usage()))?;
            crate::page::edit(ctx, &name.text).await.map(|()| none())
        }
        "hex" => {
            args.options("")?;
            let files = files(ctx, &args.words).await?;
            let guest = ctx.now(|w| w.guest()).await;
            let screen_codes = guest.is_some_and(|g| files.iter().any(|f| path::inside(&f.path, &g.folder).is_some()));
            let input = source(ctx, &args, files, input)?;
            Ok(Hex::on(input, ctx.columns, screen_codes))
        }
        "head" | "tail" => {
            let n = args.number().unwrap_or(10) as usize;
            args.options("")?;
            let input = read_from(ctx, &args, input).await?;
            Ok(if command == "head" { Head::on(input, n) } else { Tail::on(input, n) })
        }
        "from" => {
            let n = args.number().ok_or_else(|| format!("from: from where? {}", args.usage()))?;
            Ok(From::on(read_from(ctx, &args, input).await?, n))
        }
        "grep" => {
            let without = args.options("v")?.contains('v');
            if args.words.is_empty() {
                return Err(format!("grep: which text? {}", args.usage()));
            }
            let pattern = args.words.remove(0).text;
            Ok(Grep::on(read_from(ctx, &args, input).await?, &pattern, without))
        }
        "sort" => {
            let reverse = args.options("r")?.contains('r');
            let by = match args.words.first().filter(|w| !w.quoted && input.is_some()).map(|w| w.text.as_str()) {
                Some("size") => Some(By::Size),
                Some("time") => Some(By::Time),
                Some("name") => Some(By::Name),
                _ => None,
            };
            if by.is_some() {
                args.words.remove(0);
            }
            Ok(Sort::on(read_from(ctx, &args, input).await?, by.unwrap_or(By::Name), reverse))
        }
        "wc" => {
            args.options("")?;
            Ok(Fixed::row(streams::count(read_from(ctx, &args, input).await?).await?))
        }
        "echo" => Ok(say(args.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "))),
        "cp" | "mv" => copy(ctx, args, input).await,
        "rm" => rm(ctx, args, input).await,
        "mkdir" => {
            args.options("")?;
            if args.words.is_empty() {
                return Err(format!("mkdir: which name? {}", args.usage()));
            }
            for w in &args.words {
                let path = ctx.whole(&w.text);
                ctx.make_folder(&path).await.map_err(|f| says(&path, &f))?;
            }
            Ok(none())
        }
        "df" => {
            args.at_most(1)?;
            let path = ctx.whole(args.words.first().map_or("", |w| &w.text));
            let p = path.clone();
            let (free, all) = ctx.world(move |w| w.room(&p)).await.map_err(|f| says(&path, &f))?;
            Ok(say(format!("{} free of {}", text::size(free), text::size(all))))
        }
        "run" => start(ctx, args, input).await,
        "go" => {
            args.at_most(0)?;
            ctx.now(|w| w.go_on()).await.map(|()| none()).map_err(|_| "go: no game is frozen".into())
        }
        "stop" => {
            args.at_most(0)?;
            let title = ctx.now(|w| w.guest()).await.ok_or("stop: no game is running")?.title;
            ctx.now(|w| w.end()).await.map_err(|f| format!("{title}: {f}"))?;
            Ok(say(format!("{title} ended. Its state is kept.")))
        }
        "set" => set(ctx, args).await,
        "date" => {
            args.at_most(0)?;
            match ctx.now(|w| w.now()).await {
                0 => Err("date: the clock isn't set".into()),
                now => Ok(say(format!("{} {} UTC", text::date(now), text::clock(now)))),
            }
        }
        "clear" => {
            ctx.out(Out::Clear);
            Ok(none())
        }
        _ => help(args),
    }
}

/// The files of the words, with patterns in the last part of a path filled in.
async fn files(ctx: &Ctx, words: &[Word]) -> Res<Vec<Found>> {
    let mut all = Vec::new();
    for w in words {
        let whole = ctx.whole(&w.text);
        let (folder, pattern) = (path::parent(&whole), path::name(&whole));
        if w.quoted || !path::is_pattern(pattern) {
            all.push(ctx.find(&whole).await?);
            continue;
        }
        let before = all.len();
        let fitting = ctx.list(folder).await?.into_iter().filter(|e| path::fits(pattern, &e.name));
        all.extend(fitting.map(|e| Found::new(path::join(folder, &e.name), e)));
        if all.len() == before {
            return Err(format!("{}: nothing fits", w.text));
        }
    }
    Ok(all)
}

/// What a command works on: files that were named, or else what comes through the pipe.
fn source(ctx: &Ctx, args: &Args, files: Vec<Found>, input: Option<Input>) -> Res<Input> {
    match input {
        _ if !files.is_empty() => Files::of(ctx, files),
        Some(input) => Ok(input),
        None => Err(format!("{}: which file? {}", args.command, args.usage())),
    }
}

async fn read_from(ctx: &Ctx, args: &Args, input: Option<Input>) -> Res<Input> {
    source(ctx, args, files(ctx, &args.words).await?, input)
}

/// Files that come through the pipe.
async fn piped(command: &str, input: Option<Input>) -> Res<Vec<Found>> {
    let mut all = Vec::new();
    let Some(mut input) = input else { return Ok(all) };
    while let Some(batch) = input.next().await? {
        let streams::Batch::Things(things) = batch else { return Err(format!("{command}: takes files out of a pipe, not text")) };
        for t in things {
            match t {
                Thing::Entry(f) => all.push(f),
                _ => return Err(format!("{command}: takes files out of a pipe, not text")),
            }
        }
    }
    Ok(all)
}

async fn ls(ctx: &Ctx, mut args: Args) -> Res<Input> {
    let long = args.options("l")?.contains('l');
    if args.words.is_empty() {
        args.words.push(Word { text: ".".into(), quoted: false });
    }
    let mut all = Vec::new();
    for w in &args.words {
        // What fits a pattern is shown itself, a folder that was named is opened.
        let named = w.quoted || !path::is_pattern(path::name(&w.text));
        for f in files(ctx, core::slice::from_ref(w)).await? {
            if named && f.is_folder() {
                for (i, e) in ctx.list(&f.path).await?.into_iter().enumerate() {
                    if i % 256 == 255 {
                        pause().await;
                    }
                    all.push(Found::new(path::join(&f.path, &e.name), e));
                }
            } else {
                all.push(f);
            }
        }
    }
    if long {
        for f in &mut all {
            let time = if f.entry.time == 0 { String::new() } else { format!("  {} {}", text::date(f.entry.time), text::clock(f.entry.time)) };
            let size = if f.is_folder() { "folder".into() } else { text::size(f.entry.size) };
            // A line each, so that the columns stand below each other.
            f.note = Some(format!("{size}{time}"));
        }
        let longest = all.iter().map(|f| f.entry.name.chars().count()).max().unwrap_or(0).min(ctx.columns.saturating_sub(26).max(12));
        return Ok(Fixed::of(all.iter().map(|f| {
            let note = f.note.as_deref().unwrap_or_default();
            let name = format!("{:longest$}  ", f.entry.name);
            Thing::Row(vec![text::span(Ink::Normal, name), text::span(Ink::Dim, note)], None)
        })));
    }
    Ok(Fixed::of(all.into_iter().map(Thing::Entry)))
}

async fn cd(ctx: &Ctx, mut args: Args) -> Res<Input> {
    args.options("")?;
    args.at_most(1)?;
    let target = ctx.whole(args.words.first().map_or("~", |w| &w.text));
    // Every part, so that the prompt has the names as they are written on the card.
    let mut real = String::from("/");
    for part in target.split('/').filter(|p| !p.is_empty()) {
        let found = ctx.find(&path::join(&real, part)).await?;
        if !found.is_folder() {
            return Err(says(&found.path, &Fault::NotAFolder));
        }
        real = found.path;
    }
    ctx.out(Out::Folder(real));
    Ok(none())
}

/// The machine whose storage a path belongs to, if any: nothing can be renamed from there to the card.
async fn machine(ctx: &Ctx, path: &str) -> Option<String> {
    let folder = ctx.now(|w| w.guest()).await?.folder;
    path::inside(path, &folder).is_some().then_some(folder)
}

/// Files and bytes that were copied.
#[derive(Default)]
struct Done {
    files: usize,
    bytes: u64,
    told: u64,
    /// Replaces whatever is there.
    all: bool,
}

const PIECE: usize = 16 * 1024;
/// So many bytes until it tells how far it is.
const TELL: u64 = 256 * 1024;

async fn copy(ctx: &Ctx, mut args: Args, input: Option<Input>) -> Res<Input> {
    let moves = args.command == "mv";
    args.options(if moves { "" } else { "r" })?;
    let Some(to) = args.words.pop() else { return Err(format!("{}: what and where to? {}", args.command, args.usage())) };
    let mut from = files(ctx, &args.words).await?;
    from.extend(piped(args.command, input).await?);
    if from.is_empty() {
        return Err(format!("{}: where to? {}", args.command, args.usage()));
    }
    let whole = ctx.whole(&to.text);
    let target = ctx.look(&whole).await?;
    let folder = target.as_ref().filter(|t| t.is_folder()).map(|t| t.path.clone());
    if folder.is_none() && (from.len() > 1 || to.text.ends_with('/')) {
        return Err(says(&whole, if target.is_some() { &Fault::NotAFolder } else { &Fault::NotFound }));
    }
    let mut done = Done::default();
    let several = from.len() > 1;
    for f in from {
        let mut to = folder.as_ref().map_or(whole.clone(), |t| path::join(t, &f.entry.name));
        let same = path::same(&f.path, &to);
        // Another way to write its own name.
        if moves && !several && path::same(&f.path, &whole) && f.path != whole {
            to = whole.clone();
        } else if same {
            return Err(format!("{}: is the same file", path::shown(&f.path)));
        } else if f.is_folder() && path::inside(&to, &f.path).is_some() {
            return Err(format!("{}: can't go into itself", path::shown(&f.path)));
        }
        let result = if moves { move_one(ctx, &f, &to, same, several, &mut done).await } else { copy_tree(ctx, &f, &to, several, &mut done).await.map(|_| ()) };
        if let Err(why) = result {
            if done.files > 0 {
                ctx.out(Out::Lines(vec![text::line(Ink::Normal, format!("{} done, then:", text::count(done.files, "file")))]));
            }
            return Err(why);
        }
    }
    Ok(if moves { none() } else { say(text::count(done.files, "file")) })
}

/// What may be done with a path that something is to go to.
enum May {
    Keep,
    Make,
    Replace(Found),
}

/// Files that are there are only replaced if a person says so.
async fn may_replace(ctx: &Ctx, to: &str, several: bool, done: &mut Done) -> Res<May> {
    let Some(old) = ctx.look(to).await? else { return Ok(May::Make) };
    if old.is_folder() {
        return Err(says(&old.path, &Fault::Exists));
    }
    if !done.all && old.entry.kind != Kind::Value {
        let buttons: &[&str] = if several { &["Replace", "Keep", "All"] } else { &["Replace", "Keep"] };
        match ctx.ask(format!("{} is there already. Replace it?", path::shown(&old.path)), buttons).await {
            0 => (),
            1 => return Ok(May::Keep),
            _ => done.all = true,
        }
    }
    Ok(May::Replace(old))
}

async fn move_one(ctx: &Ctx, from: &Found, to: &str, same: bool, several: bool, done: &mut Done) -> Res<()> {
    if machine(ctx, &from.path).await != machine(ctx, to).await {
        let kept = copy_tree(ctx, from, to, several, done).await?;
        // Nothing goes away that wasn't copied.
        if kept == 0 {
            remove_tree(ctx, from).await?;
        }
        return Ok(());
    }
    if !same {
        match may_replace(ctx, to, several, done).await? {
            May::Keep => return Ok(()),
            May::Make => (),
            May::Replace(old) => ctx.remove(&old.path).await?,
        }
    }
    ctx.rename(&from.path, to).await?;
    done.files += 1;
    Ok(())
}

/// How many files a person wanted to keep as they were.
async fn copy_tree(ctx: &Ctx, from: &Found, to: &str, several: bool, done: &mut Done) -> Res<usize> {
    let several = several || from.is_folder();
    let mut kept = 0;
    let mut open = vec![(from.clone(), String::from(to))];
    while let Some((f, to)) = open.pop() {
        if f.is_folder() {
            match ctx.look(&to).await? {
                Some(t) if !t.is_folder() => return Err(says(&to, &Fault::NotAFolder)),
                Some(_) => (),
                None => ctx.make_folder(&to).await.map_err(|e| says(&to, &e))?,
            }
            let inside = ctx.list(&f.path).await?;
            open.extend(inside.into_iter().rev().map(|e| (Found::new(path::join(&f.path, &e.name), e.clone()), path::join(&to, &e.name))));
            continue;
        }
        match may_replace(ctx, &to, several, done).await? {
            May::Keep => kept += 1,
            May::Make => copy_file(ctx, &f.path, &to, false, done).await?,
            May::Replace(old) => copy_file(ctx, &f.path, &to, old.entry.kind == Kind::Value, done).await?,
        }
    }
    Ok(kept)
}

async fn copy_file(ctx: &Ctx, from: &str, to: &str, value: bool, done: &mut Done) -> Res<()> {
    let mut at = 0;
    loop {
        let data = ctx.read(from, at, PIECE).await?;
        let len = data.len() as u64;
        if len == 0 && at > 0 {
            break;
        }
        if !value {
            ctx.unfinished(Some(to));
        }
        ctx.write(to, at, data).await?;
        if len == 0 {
            break;
        }
        at += len;
        done.bytes += len;
        if done.bytes >= done.told + TELL {
            done.told = done.bytes;
            ctx.status(format!("{}  {}", text::count(done.files, "file"), text::size(done.bytes)));
        }
    }
    ctx.unfinished(None);
    done.files += 1;
    Ok(())
}

async fn rm(ctx: &Ctx, mut args: Args, input: Option<Input>) -> Res<Input> {
    let options = args.options("rf")?;
    let mut all = files(ctx, &args.words).await?;
    all.extend(piped("rm", input).await?);
    let Some(first) = all.first() else { return Err(format!("rm: what? {}", args.usage())) };
    if let Some(f) = all.iter().find(|f| f.path == "/") {
        return Err(says(&f.path, &Fault::ReadOnly));
    }
    if let Some(f) = all.iter().find(|f| f.is_folder() && !options.contains('r')) {
        return Err(format!("{}: is a folder. rm -r removes it and all in it", path::shown(&f.path)));
    }
    if !options.contains('f') {
        let question = match &all[..] {
            [f] if f.is_folder() => format!("Remove the folder {} and all in it?", first.entry.name),
            [f] => format!("Remove {}?", f.entry.name),
            _ if all.iter().any(Found::is_folder) => format!("Remove these {}, folders with all in them?", all.len()),
            _ => format!("Remove these {} files?", all.len()),
        };
        if ctx.ask(question, ERASE).await != 0 {
            return Ok(none());
        }
    }
    let mut n = 0;
    for f in &all {
        n += remove_tree(ctx, f).await?;
        if f.is_folder() && path::inside(&ctx.folder, &f.path).is_some() {
            ctx.out(Out::Folder(path::parent(&f.path).into()));
        }
    }
    Ok(say(format!("{n} removed")))
}

/// How many files and folders it were.
async fn remove_tree(ctx: &Ctx, f: &Found) -> Res<usize> {
    let mut open = vec![(f.path.clone(), f.is_folder())];
    let mut n = 0usize;
    while let Some((path, full)) = open.pop() {
        if full {
            // Comes again when it is empty.
            open.push((path.clone(), false));
            open.extend(ctx.list(&path).await?.into_iter().map(|e| (path::join(&path, &e.name), e.kind == Kind::Folder)));
            continue;
        }
        ctx.remove(&path).await?;
        n += 1;
        if n.is_multiple_of(20) {
            ctx.status(format!("{n} removed"));
        }
    }
    Ok(n)
}

/// Games and states in a folder whose names begin like this; with `deep` in its folders, too. A whole name counts alone.
async fn beginning(ctx: &Ctx, folder: String, start: &str, deep: bool) -> Res<Vec<Found>> {
    let (mut folders, mut games) = (Vec::from([folder]), Vec::new());
    let mut looked = 0;
    while let Some(folder) = folders.pop().filter(|_| looked < 1000) {
        looked += 1;
        for e in ctx.list(&folder).await? {
            match e.kind {
                Kind::Folder if deep => folders.push(path::join(&folder, &e.name)),
                Kind::Game | Kind::State if path::behind(&e.name, start).is_some() => games.push(Found::new(path::join(&folder, &e.name), e)),
                _ => {}
            }
        }
    }
    let stem = |f: &Found| f.entry.name.rsplit_once('.').map_or(f.entry.name.as_str(), |(stem, _)| stem).chars().count() == start.chars().count();
    if games.len() > 1 && let Some(i) = games.iter().position(stem) {
        games = Vec::from([games.swap_remove(i)]);
    }
    Ok(games)
}

async fn start(ctx: &Ctx, mut args: Args, input: Option<Input>) -> Res<Input> {
    args.options("")?;
    args.at_most(1)?;
    let is_game = |k: Kind| matches!(k, Kind::Game | Kind::State);
    let found = match args.words.first() {
        None => piped("run", input).await?.into_iter().find(|f| is_game(f.entry.kind)).ok_or_else(|| format!("run: which game? {}", args.usage()))?,
        Some(w) => {
            let whole = ctx.whole(&w.text);
            match ctx.look(&whole).await? {
                Some(f) => f,
                None => {
                    // The start of a name is enough if only one game has it: here, or else anywhere below the games.
                    let start = path::name(&whole);
                    let mut games = beginning(ctx, path::parent(&whole).into(), start, false).await?;
                    if games.is_empty() && !w.text.contains('/') {
                        games = beginning(ctx, GAMES.into(), start, true).await.unwrap_or_default();
                    }
                    match games.len() {
                        0 => return Err(says(&whole, &Fault::NotFound)),
                        1 => games.remove(0),
                        n => return Err(format!("{}: {n} games start like this", w.text)),
                    }
                }
            }
        }
    };
    if !is_game(found.entry.kind) {
        return Err(format!("{}: isn't a game or a state", path::shown(&found.path)));
    }
    let old = ctx.now(|w| w.guest_picture()).await;
    let p = found.path.clone();
    ctx.world(move |w| w.start(&p)).await.map_err(|f| says(&found.path, &f))?;
    let title = ctx.now(|w| w.guest()).await.map_or(found.entry.name, |g| g.title);
    ctx.out(Out::Started { title, path: found.path, old });
    Ok(none())
}

fn setting_name(all: &'static [&'static str], typed: &str) -> Option<&'static str> {
    all.iter().copied().find(|s| path::same(s, typed))
}

async fn setting(ctx: &Ctx, name: &'static str, words: &[Word]) -> Res<Input> {
    let now: Setting = ctx.now(move |w| w.setting(name)).await.ok_or_else(|| format!("{name}: can't be set now"))?;
    let words: Vec<&str> = words.iter().map(|w| w.text.as_str()).skip_while(|w| *w == "=").collect();
    let value = match words[..] {
        [] => return Ok(Fixed::of([Thing::Setting(name.into(), now.value)])),
        [one] => one,
        _ => return Err(format!("{name}: one value is enough")),
    };
    let value = match value {
        "on" if (now.min, now.max) == (0, 1) => Some(1),
        "off" if (now.min, now.max) == (0, 1) => Some(0),
        v => match v.strip_prefix('-') {
            Some(v) => text::number(v).and_then(|n| i32::try_from(n).ok()).map(|n| -n),
            None => text::number(v).and_then(|n| i32::try_from(n).ok()),
        },
    };
    let value = value.filter(|v| (now.min..=now.max).contains(v)).ok_or_else(|| format!("{name}: goes from {} to {}", now.min, now.max))?;
    ctx.now(move |w| w.set(name, value)).await.map_err(|f| format!("{name}: {f}"))?;
    Ok(none())
}

async fn set(ctx: &Ctx, mut args: Args) -> Res<Input> {
    if args.words.is_empty() {
        let all = ctx.now(|w| w.settings().iter().filter_map(|s| w.setting(s).map(|v| Thing::Setting((*s).into(), v.value))).collect::<Vec<_>>()).await;
        return Ok(Fixed::of(all));
    }
    let first = args.words.remove(0).text;
    let typed = first.clone();
    let name = ctx.now(move |w| setting_name(w.settings(), &typed)).await;
    setting(ctx, name.ok_or_else(|| format!("{first}: no such setting. set shows them all"))?, &args.words).await
}

async fn assign(ctx: &Ctx, name: &str, value: &str) -> Res<()> {
    let typed = String::from(name);
    if let Some(name) = ctx.now(move |w| setting_name(w.settings(), &typed)).await {
        return setting(ctx, name, &[Word { text: value.into(), quoted: true }]).await.map(|_| ());
    }
    let found = ctx.find(&ctx.whole(name)).await?;
    if found.entry.kind != Kind::Value {
        return Err(format!("{}: isn't a value. echo text > file writes a file", path::shown(&found.path)));
    }
    ctx.write(&found.path, 0, value.into()).await
}

fn help(args: Args) -> Res<Input> {
    args.at_most(1)?;
    let row = |line: Line| Thing::Row(line, None);
    if let Some(w) = args.words.first() {
        let known = COMMANDS.iter().find(|c| path::same(c.0, &w.text));
        let (_, usage, what) = known.ok_or_else(|| format!("{}: no such command. help shows them all", w.text))?;
        return Ok(Fixed::of([row(text::line(Ink::Bright, *usage)), row(text::line(Ink::Normal, *what))]));
    }
    let commands = COMMANDS.iter().map(|(name, _, what)| row(vec![text::span(Ink::Bright, format!("{name:7}")), text::span(Ink::Normal, *what)]));
    let more = [
        ("a | b", "b works on what a says"),
        ("a > file", "into a file, >> behind it"),
        ("name = 2", "changes a value"),
        ("Tab", "finishes a word; on an empty line it goes up to the answers"),
        ("Up", "lines from before; Shift+Up: answers"),
        ("Ctrl+C", "stops a command"),
    ];
    let more = more.iter().map(|(key, what)| row(vec![text::span(Ink::Bright, format!("{key:9}")), text::span(Ink::Dim, *what)]));
    Ok(Fixed::of(commands.chain([row(vec![])]).chain(more)))
}

/// The line that does what choosing a thing means.
pub fn line_for(folder: &str, target: &Target) -> Option<String> {
    let (path, command) = match target {
        Target::Line(line) => return Some(line.clone()),
        Target::Path(path, kind) => match kind {
            Kind::Folder => (path, "ls"),
            Kind::Game | Kind::State => (path, "run"),
            Kind::File => (path, "cat"),
            Kind::Value => return None,
        },
    };
    Some(format!("{command} {}", parse::quote(&path::typed(folder, path), false)))
}
