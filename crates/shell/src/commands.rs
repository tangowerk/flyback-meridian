//! The commands.

use crate::{
    complete::Names,
    aside::Standing,
    filters::{self, Cut, Find, Tee, Test, Tr, Uniq, Wanted},
    awk::Source,
    grep::{Grep, How, MOST_AROUND},
    menus,
    bytes, fit::{self, Column}, history, info, less, marks, more,
    pack::{self, Does, How as GzipHow, Make, Take},
    parse::{self, Word},
    path, program, rare,
    regex::Regex,
    safe::Writer,
    sed::Sed,
    settings,
    share::NET,
    streams::{self, By, Bytes, Chain, Key, LastBytes, Lines, Order, Files, Fixed, Follow, From, Head, Hex, Input, Sort, Tail},
    table,
    sums, text, tools,
    hdimage::Wanted as HardDisk,
    unzip::Wanted as Unzip,
    walk::{Listed, MOST_FILES, TOO_MANY, Walk, Way, few},
    when,
    work::{Ctx, Found, Out, Res, Target, Thing, pause, says},
};
use alloc::{boxed::Box, collections::{BTreeMap, VecDeque}, format, string::String, vec, vec::Vec};
use core::{future::{Future, poll_fn}, iter::Peekable, pin::Pin, task::Poll::{Pending, Ready}};
use flyback_games::OneOf;
use flyback_home::{Disks, Entry, Event, Fault, Ink, Kind, Open, TONES, Unsaid, Use, Where, Wish, Zone};
use flyback_systems::{System, is_zip};

/// What the GPL wants a program with a prompt to say (section 5d), and where the names of all are.
const ABOUT: &str = "Flyback Meridian, an operating system for the tube.\nCopyright (C) 2026 tangowerk\n\nFree software: you may use it, pass it on and change it under the GNU General Public License, version 3. There is no warranty, as far as the law allows.\n\nSource: github.com/tangowerk/flyback-meridian\n\nIt has work of others in it, among them badline, font8x8 by Daniel Hepper, the drive sounds of VICE (Kajtar Zsolt) and WinUAE (James Bagg, Toni Wilen), smoltcp, sunset and many more crates of Rust. The card has free games for the Vectrex, with their authors in /games/vectrex/Homebrew/CREDITS.txt. All of them with their licenses are in /system/licenses. A card without these files: they are beside every release there.";

/// Why there is no such command, and what may have been meant.
pub fn unknown(name: &str) -> String {
    let missing = match name {
        "chmod" | "chown" | "chgrp" | "umask" | "su" | "sudo" | "whoami" | "id" | "logname" | "who" => "there is only one user here, who may do everything",
        "bg" | "wait" | "nohup" | "nice" | "disown" => "one thing at a time, nothing goes on in the background",
        "at" | "cron" | "crontab" | "batch" => "nothing starts by the clock. watch and sleep wait in the front",
        "make" => "a script does it, with [ new -nt old ] in front of what takes long",
        "ln" | "readlink" | "mkfifo" | "mknod" => "the card has only files and folders",
        _ => "",
    };
    if !missing.is_empty() {
        return format!("{name}: no such command, {missing}");
    }
    let known = table::NEARLY.iter().find(|f| f.0.split(' ').any(|n| path::same(n, name))).and_then(|f| table::find(f.1));
    known.map_or_else(|| format!("{name}: no such command. help shows them all"), |c| format!("{name}: no such command. Here it is {}: {}", c.name, c.what))
}

/// `"$x"` with nothing in it. As a path it would be the folder one is in, and `rm -r "$x"` would empty that.
pub const NO_NAME: &str = "\"\": not found";

/// Where games and files for apps are looked for that are not in the folder one is in.
pub(crate) const GAMES: [&str; 3] = ["/games", "/music", "/pictures"];
pub(crate) const APPS: &str = "/apps";
/// Their entries are offered for `run`, too.
pub const OFFERED: [&str; 3] = [APPS, GAMES[1], GAMES[2]];
const GROW: &[&str] = &["Not now", "Restart and do it"];
const LOSE: &[&str] = &["Not now", "Switch off anyway"];
const ERASE: &[&str] = &["Remove", "Keep"];

pub struct Args {
    pub command: &'static str,
    /// Its options, each with its value.
    pub flags: table::Flags,
    /// All else.
    pub words: Vec<Word>,
}

impl Args {
    pub fn has(&self, option: char) -> bool {
        self.flags.iter().any(|f| f.0 == option)
    }

    /// Of an option that takes one: the last counts.
    pub fn value(&self, option: char) -> Option<&str> {
        self.flags.iter().rfind(|f| f.0 == option).map(|f| f.1.as_str())
    }

    pub fn texts(&self) -> Vec<&str> {
        self.words.iter().map(|w| w.text.as_str()).collect()
    }

    fn usage(&self) -> String {
        table::how_to(self.command)
    }

    /// The names of its options.
    fn letters(&self) -> String {
        self.flags.iter().map(|f| f.0).collect()
    }

    /// All words as one name, also without quotes, for whoever takes only one.
    pub fn name(&self) -> Option<String> {
        (!self.words.is_empty()).then(|| self.texts().join(" "))
    }

    pub fn at_most(&self, n: usize) -> Res<()> {
        if self.words.len() > n { Err(format!("{}: too many words. {}", self.command, self.usage())) } else { Ok(()) }
    }

    /// A number in front (also as `-3`), as `from 3 file` has it.
    fn number(&mut self) -> Option<u64> {
        let word = self.words.first().filter(|w| !w.quoted)?;
        let n = text::number(word.text.strip_prefix('-').unwrap_or(&word.text))?;
        self.words.remove(0);
        Some(n)
    }
}

pub fn is_known(command: &str) -> bool {
    table::find(command).is_some_and(|c| !c.is_shell())
}

/// Whether the command fills in `*.d64` by itself.
pub fn finds_files(command: &str) -> bool {
    table::find(command).is_some_and(|c| c.finds_files())
}

pub fn is_script(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, ending)| !stem.is_empty() && path::same(ending, "sh"))
}

pub fn none() -> Input {
    Fixed::of([])
}

pub fn say(words: impl Into<String>) -> Input {
    Fixed::row(text::line(Ink::Normal, words))
}

pub fn say_all(lines: impl IntoIterator<Item = String>) -> Input {
    Fixed::of(lines.into_iter().map(|l| Thing::Row(text::line(Ink::Normal, l), None)))
}

/// `last`: how it went counts for the whole line.
pub async fn stage(ctx: &Ctx, mut words: Vec<Word>, input: Option<Input>, last: bool) -> Res<Input> {
    let first = words.remove(0);
    let row = match table::find(&first.text).filter(|c| !c.is_shell()) {
        Some(row) => row,
        // As a path it would be the folder one is in: `"$x"` with nothing in it.
        None if first.text.is_empty() => {
            ctx.port.borrow_mut().failure = Some(127);
            return Err(NO_NAME.into());
        }
        None => {
            let name = first.text.clone();
            if let Some(name) = ctx.now(move |w| setting_name(w.settings(), &name)).await {
                return if table::asks_alone(&words) { crate::help::help(ctx, Some(name)).await } else { settings::setting(ctx, name, &words).await };
            }
            // A path alone does what choosing the thing would do.
            let found = ctx.look(&ctx.whole(&first.text)).await.ok().flatten().filter(|_| words.is_empty() && input.is_none());
            // In no list: whoever finds it, finds it. A file of that name goes first.
            if found.is_none() && let Some(known) = crate::joshua::caller(&first.text) && words.is_empty() && input.is_none() && last && is_seen(ctx) {
                return crate::joshua::open(ctx, known).await.map(|()| none());
            }
            let command = match found.as_ref().map(|f| f.entry.kind) {
                None => {
                    ctx.port.borrow_mut().failure = Some(127);
                    return Err(unknown(&first.text));
                }
                Some(Kind::Folder) => "ls",
                Some(Kind::Game | Kind::State) => "run",
                Some(Kind::File | Kind::Value) => "cat",
            };
            words.push(Word { quoted: true, ..first });
            table::find(command).ok_or_else(|| unknown(command))?
        }
    };
    let command = row.name;
    if command == "tar" {
        pack::dashed(&mut words);
    }
    if command == "sed" {
        // An ending may stand behind it, but never as the next word.
        let ending = |w: &Word| w.text.strip_prefix("-i").filter(|e| !w.quoted && !e.is_empty()).map(String::from);
        if let Some(i) = words.iter().position(|w| ending(w).is_some()) {
            let copy = ending(&words[i]).unwrap_or_default();
            words[i].text = "-i".into();
            words.insert(i + 1, Word { text: format!("-I{copy}"), quoted: false });
        }
    }
    if command == "patch" {
        crate::patch::long(&mut words, crate::patch::LONG);
    }
    if command == "cpio" {
        crate::patch::long(&mut words, crate::cpio::LONG);
    }
    let (flags, mut words) = row.take(words)?;
    // The pipe by its name.
    if input.is_some() && !matches!(command, "tr" | "ssh" | "awk") && !row.is_shell() {
        let alone = !matches!(command, "cat" | "paste" | "comm" | "cmp" | "diff");
        // What it looks for stands in front.
        let behind = (matches!(command, "grep" | "sed") && !flags.iter().any(|f| matches!(f.0, 'e' | 'f'))) as usize;
        let is_pipe = |w: &Word| w.text == "/dev/stdin" || w.text == "-" && !w.quoted;
        if alone && words.len() == behind + 1 && is_pipe(&words[behind]) {
            words.pop();
        } else if !alone {
            words.iter_mut().filter(|w| w.text == "/dev/stdin").for_each(|w| *w = Word { text: "-".into(), quoted: false });
        }
    }
    if crate::net::COMMANDS.contains(&command) {
        return Ok(crate::net::start(ctx, row, flags, words, input, last));
    }
    let mut args = Args { command, flags, words };
    match command {
        "ls" => ls(ctx, args).await,
        "cd" => cd(ctx, args).await,
        "pwd" => {
            args.at_most(0)?;
            Ok(say(ctx.folder.clone()))
        }
        "cat" => {
            let numbered = args.has('n');
            // `-` is what comes through the pipe.
            let pipe = args.words.iter().any(|w| !w.quoted && w.text == "-");
            let input = if pipe { Chain::on(each(ctx, &args, input, usize::MAX).await?) } else { read_from(ctx, &args, input).await? };
            Ok(if numbered { more::numbered(input, false) } else { input })
        }
        "less" => {
            let name = match &args.words[..] {
                [] => "the pipe".into(),
                [one] => one.text.clone(),
                [one, more @ ..] => format!("{} and {} more", one.text, more.len()),
            };
            let input = read_from(ctx, &args, input).await?;
            page_by_page(ctx, name, input, less::How { numbers: args.has('N'), chop: args.has('S'), fold: args.has('i'), glance: false }).await
        }
        "man" => {
            // `man 1 ls`
            if args.words.len() > 1 && args.words[0].text.parse::<u8>().is_ok() {
                args.words.remove(0);
            }
            let is_search = args.value('k').is_some();
            let title = core::iter::once("man").chain(args.texts()).collect::<Vec<_>>().join(" ");
            let input = manual(ctx, args).await?;
            if is_search {
                return Ok(input);
            }
            page_by_page(ctx, title, input, less::How::default()).await
        }
        "tree" => {
            let deepest = args.value('L').map_or(Some(usize::MAX), |n| n.parse().ok()).filter(|n| *n > 0).ok_or("tree: -L how deep?")?;
            Ok(info::tree(ctx, starts(ctx, &args.words).await?, info::Tree { all: args.has('a'), folders: args.has('d'), deepest }))
        }
        "stat" | "file" => {
            if args.words.is_empty() {
                return Err(format!("{command}: which file? {}", args.usage()));
            }
            let all = starts(ctx, &args.words).await?;
            if command == "stat" { info::stat(ctx, all, args.value('c')).await } else { info::file(ctx, all, args.has('b')).await }
        }
        "free" => {
            args.at_most(0)?;
            Ok(info::free(ctx, args.letters().chars().rfind(|c| "bkm".contains(*c))).await)
        }
        "ps" => crate::tasks::ps(ctx, &args.texts()).await,
        "top" => {
            args.at_most(0)?;
            crate::tasks::top(ctx, args.value('d'), args.value('n'), args.has('b')).await
        }
        "kill" => {
            let anyway = args.has('9');
            crate::tasks::kill(ctx, args.words.into_iter().map(|w| w.text).collect(), anyway).await
        }
        "uptime" => {
            args.at_most(0)?;
            info::uptime(ctx, args.has('p'), args.has('s')).await
        }
        "uname" => {
            args.at_most(0)?;
            Ok(info::uname(ctx, &args.flags).await)
        }
        "ver" => {
            args.at_most(0)?;
            Ok(info::ver(ctx).await)
        }
        "sync" => sync(ctx, &args.words).await,
        "ip" => {
            let keeps = args.has('k');
            crate::address::ip(ctx, args.words, keeps).await
        }
        "hostname" if args.has('r') || !args.words.is_empty() => {
            args.at_most(if args.has('r') { 0 } else { 1 })?;
            crate::address::rename(ctx, args.words.into_iter().next().map(|w| w.text)).await
        }
        "hostname" => {
            args.at_most(0)?;
            info::hostname(ctx, args.has('I')).await
        }
        "cal" => {
            args.at_most(2)?;
            info::cal(ctx, &args.texts(), args.has('s'), args.has('y')).await
        }
        "md5sum" | "sha256sum" | "cksum" | "sum" => {
            if args.words.is_empty() && input.is_none() {
                return Err(format!("{command}: which file? {}", args.usage()));
            }
            let kind = match command {
                "md5sum" => sums::Kind::Md5,
                "sha256sum" => sums::Kind::Sha256,
                "cksum" => sums::Kind::Crc,
                _ => sums::Kind::Old,
            };
            Ok(sums::sums(ctx, kind, args.has('c'), args.words, input))
        }
        "uuencode" => {
            args.at_most(2)?;
            // The last word is the name it gets.
            let name = args.words.pop().ok_or_else(|| format!("uuencode: which name does it get? {}", args.usage()))?.text;
            if args.words.is_empty() && input.is_none() {
                args.words.push(Word { text: name.clone(), quoted: true });
            }
            let input = read_from(ctx, &args, input).await?;
            Ok(sums::uuencode(input, path::name(&name)))
        }
        "uudecode" => {
            args.at_most(1)?;
            let (name, bytes) = sums::uudecode(read_from(ctx, &args, input).await?).await?;
            // It comes from somebody else: only into this folder, and never over a file that is there.
            let to = args.value('o').map_or_else(|| String::from(path::name(&name)), String::from);
            if matches!(to.as_str(), "-" | "/dev/stdout") {
                return Ok(bytes);
            }
            if matches!(to.as_str(), "" | "." | ".." | "~") {
                return Err(format!("uudecode: {name} isn't a name for a file. -o name gives another one"));
            }
            if !args.has('o') && !args.has('f') && ctx.look(&ctx.whole(&to)).await?.is_some() {
                return Err(format!("uudecode: {to} is there already. -f replaces it, -o name gives another one"));
            }
            streams::store(ctx, bytes, &to, false).await.map(|()| none())
        }
        "iconv" => {
            if args.has('l') {
                return Ok(say(rare::NAMES));
            }
            let input = read_from(ctx, &args, input).await?;
            rare::iconv(input, args.value('f').unwrap_or("UTF-8"), args.value('t').unwrap_or("UTF-8"), args.has('c'))
        }
        "dd" => {
            let dd = rare::Dd::read(&args.texts())?;
            args.words = dd.from.iter().map(|f| Word { text: f.clone(), quoted: true }).collect();
            let input = read_from(ctx, &args, input).await?;
            // It may be the file that it changes: a new one takes its place at the end.
            ctx.port.borrow_mut().reads.clear();
            dd.run(ctx, input).await
        }
        "expand" | "unexpand" => {
            let width = args.value('t').map_or(Some(8), |n| n.parse().ok()).filter(|n| (1..=1000).contains(n)).ok_or_else(|| format!("{command}: -t how many letters?"))?;
            let back = command == "unexpand";
            let only = if back { !args.has('a') && !args.has('t') } else { args.has('i') };
            Ok(rare::tabs(read_from(ctx, &args, input).await?, width, back, only))
        }
        "ts" => {
            args.at_most(1)?;
            let input = input.ok_or_else(|| format!("ts: takes lines out of a pipe. {}", args.usage()))?;
            rare::stamped(ctx, input, args.texts().first().copied())
        }
        "pathchk" => {
            if args.words.is_empty() {
                return Err(format!("pathchk: which name? {}", args.usage()));
            }
            for name in args.texts() {
                if let Some(why) = rare::unfit(name, args.has('p')) {
                    ctx.fault(format!("{name}: {why}"));
                }
            }
            Ok(none())
        }
        "getconf" => {
            args.at_most(2)?;
            let name = args.words.first().map_or("", |w| w.text.as_str());
            rare::getconf(name).map(say).ok_or_else(|| format!("getconf: {name}: nobody knows that here. {}", args.usage()))
        }
        "base64" => {
            let width = args.value('w').map_or(Some(76), |n| n.parse().ok()).ok_or("base64: -w how many letters?")?;
            let input = read_from(ctx, &args, input).await?;
            Ok(if args.has('d') { sums::decode(input, args.has('i')) } else { sums::encode(input, width) })
        }
        "strings" => bytes::strings(read_from(ctx, &args, input).await?, &args.flags),
        "xxd" => bytes::xxd(read_from(ctx, &args, input).await?, &args.flags, ctx.width()),
        "od" => bytes::od(read_from(ctx, &args, input).await?, &args.flags, ctx.width()),
        "yes" => Ok(bytes::yes(&args.texts())),
        "join" => {
            let mut both = each(ctx, &args, input, 2).await?.into_iter();
            let (Some(a), Some(b)) = (both.next(), both.next()) else { return Err(format!("join: which two files? {}", args.usage())) };
            bytes::join(a, b, &args.flags)
        }
        "split" => {
            args.at_most(2)?;
            let name = if args.words.len() == 2 { args.words.pop() } else { None }.map_or("x".into(), |w| w.text);
            args.words.retain(|w| w.quoted || w.text != "-");
            let input = read_from(ctx, &args, input).await?;
            bytes::split(ctx, input, &name, &args.flags).await.map(|()| none())
        }
        "bc" => {
            // Files go there as if they came through the pipe: the program outside gets to none.
            let input = if args.words.is_empty() && input.is_none() && is_seen(ctx) { None } else { Some(read_from(ctx, &args, input).await?) };
            args.words.clear();
            return outside(ctx, args, input).await;
        }
        "mc" => {
            args.at_most(2)?;
            let folders = args.words.into_iter().map(|w| w.text).collect();
            // Large, and scripts within scripts have it on the stack.
            Box::pin(crate::commander::run(ctx, folders)).await?;
            Ok(none())
        }
        "edit" | "vi" => {
            args.at_most(1)?;
            let name = args.words.first().ok_or_else(|| format!("{command}: which file? {}", args.usage()))?;
            if ctx.elsewhere {
                return Err(format!("{command}: only somebody in the shell can write there. scp or sftp bring a text here"));
            }
            crate::page::edit(ctx, &name.text, command == "vi").await.map(|()| none())
        }
        "hex" => {
            let files = files(ctx, &args.words).await?;
            let guest = ctx.now(|w| w.guest()).await;
            let screen_codes = guest.is_some_and(|g| files.iter().any(|f| path::inside(&f.path, &g.folder).is_some()));
            let input = source(ctx, &args, files, input)?;
            Ok(Hex::on(input, ctx.columns, screen_codes))
        }
        "head" | "tail" => {
            // Both also as POSIX has them: -n 5, tail -n +5, -c 100.
            let asked = args.flags.iter().rfind(|f| matches!(f.0, 'n' | 'c')).cloned();
            // -5, as it was before POSIX.
            let old = if asked.is_none() && args.words.first().is_some_and(|w| w.text.starts_with('-')) { args.number() } else { None };
            let bytes = asked.as_ref().is_some_and(|f| f.0 == 'c');
            let count = asked.map(|f| f.1).or(old.map(|n| format!("{n}"))).unwrap_or("10".into());
            let n = text::number(count.trim_start_matches(['+', '-'])).ok_or_else(|| format!("{command}: {count} isn't a number"))?;
            let part = |input: Input| -> Res<Input> {
                Ok(match (command, count.starts_with('+'), bytes) {
                    ("head", _, false) if count.starts_with('-') && old.is_none() => more::without_last(input, n)?,
                    ("head", _, true) if count.starts_with('-') => return Err("head: -c only as -c 100, from the start on".into()),
                    ("head", _, true) => Bytes::on(input, 0, n),
                    ("head", ..) => Head::on(input, n as usize),
                    (_, true, true) => Bytes::on(input, n.saturating_sub(1), u64::MAX),
                    (_, true, false) => From::on(input, n),
                    (_, _, true) => LastBytes::on(input, n)?,
                    _ => Tail::on(input, n as usize),
                })
            };
            let follows = args.has('f');
            let files = starts_of(ctx, &args.words).await?;
            let titled = if args.has('q') { false } else { args.has('v') || args.words.len() > 1 || files.len() > 1 };
            if titled && !follows && !files.is_empty() {
                let mut all = Vec::new();
                for f in files {
                    let title = format!("{}==> {} <==\n", if all.is_empty() { "" } else { "\n" }, f.entry.name);
                    match Files::of(ctx, vec![f]) {
                        Ok(input) => all.extend([tools::raw(title), part(input)?]),
                        Err(why) => ctx.fault(why),
                    }
                }
                return Ok(Chain::on(all));
            }
            if files.len() > 1 && !follows {
                let mut all = Vec::new();
                for f in files {
                    match Files::of(ctx, vec![f]) {
                        Ok(input) => all.push(part(input)?),
                        Err(why) => ctx.fault(why),
                    }
                }
                return Ok(Chain::on(all));
            }
            // Up to where it goes on from then, whoever writes meanwhile.
            let follow = match &files[..] {
                [file] if follows => Some((Follow::on(ctx, file), file.entry.size)),
                // As others have it: what comes through the pipe is followed anyway.
                [] if follows && input.is_some() => None,
                _ if follows => return Err("tail: -f follows one file".into()),
                _ => None,
            };
            let mut input = source(ctx, &args, files, input)?;
            if let Some((_, size)) = follow {
                input = Bytes::on(input, 0, size);
            }
            let out = part(input)?;
            Ok(match follow {
                Some((follow, _)) => Chain::on(vec![out, follow]),
                None => out,
            })
        }
        "from" => {
            let n = args.number().ok_or_else(|| format!("from: from where? {}", args.usage()))?;
            Ok(From::on(read_from(ctx, &args, input).await?, n))
        }
        "grep" => grep(ctx, args, input, last).await,
        "sed" => sed(ctx, args, input).await,
        "awk" => awk(ctx, args, input).await,
        "sort" => {
            let flags = core::mem::take(&mut args.flags);
            let has = |c| flags.iter().any(|f| f.0 == c);
            let mut all = Key::default();
            flags.iter().for_each(|f| _ = all.letter(f.0));
            if has('b') {
                all.from = (1, 1, true);
            }
            let mut keys = Vec::new();
            for (_, key) in flags.iter().filter(|f| f.0 == 'k').take(20) {
                // What ls and the like show is known by its name, too.
                let by = match key.as_str() {
                    "size" => Some(By::Size),
                    "time" => Some(By::Time),
                    "name" => Some(By::Name),
                    _ => None,
                };
                keys.push(match by {
                    Some(by) => Key { by, ..all },
                    None => Key::read(key, &all).ok_or_else(|| format!("sort: -k {key} isn't name, size or time, nor like 2, 2,3 or 2.1,2.5n"))?,
                });
            }
            if keys.is_empty() {
                keys.push(all);
            }
            let how = Order { keys, reverse: all.reverse, only: has('u'), stable: has('s'), tab: flags.iter().find(|f| f.0 == 't').and_then(|f| if f.1 == "\\t" { Some('\t') } else { f.1.chars().next() }) };
            let input = read_from(ctx, &args, input).await?;
            if has('c') {
                let wrong = how.wrong(input).await?;
                ctx.code(wrong.is_some() as i32);
                return wrong.map_or(Ok(none()), |line| {
                    // An answer.
                    ctx.port.borrow_mut().failure = Some(1);
                    Err(format!("sort: not in order: {line}"))
                });
            }
            let sorted = Sort::on(input, how);
            let Some((_, to)) = flags.iter().find(|f| f.0 == 'o') else { return Ok(sorted) };
            // All of it is read before the first line is written: it may be the same file.
            let reads = core::mem::take(&mut ctx.port.borrow_mut().reads);
            let done = streams::store(ctx, sorted, &ctx.whole(to), false).await;
            ctx.port.borrow_mut().reads = reads;
            done.map(|()| none())
        }
        "tac" | "rev" | "nl" => {
            // nl -ba: all lines.
            let all = args.value('b') == Some("a");
            let input = read_from(ctx, &args, input).await?;
            Ok(match command {
                "tac" => more::tac(input),
                "rev" => more::rev(input),
                _ => more::numbered(input, !all),
            })
        }
        "fold" => {
            let width = args.value('w').map_or(Some(80), |n| n.parse().ok()).filter(|n| *n > 0).ok_or_else(|| format!("fold: how many letters? {}", args.usage()))?;
            Ok(more::fold(read_from(ctx, &args, input).await?, width, args.has('s')))
        }
        "paste" => {
            let by = args.value('d').map_or("\t".into(), tools::unescape);
            let inputs = each(ctx, &args, input, usize::MAX).await?;
            Ok(more::paste(inputs, by.chars().collect(), args.has('s')))
        }
        "comm" => {
            let without = ['1', '2', '3'].map(|c| args.has(c));
            let mut both = each(ctx, &args, input, 2).await?.into_iter();
            let (Some(a), Some(b)) = (both.next(), both.next()) else { return Err(format!("comm: which two files? {}", args.usage())) };
            Ok(more::comm(a, b, without))
        }
        "diff" => {
            args.at_most(2)?;
            return outside(ctx, args, input).await;
        }
        "ed" => {
            args.at_most(1)?;
            return outside(ctx, args, input).await;
        }
        // A file goes there as if it came through the pipe: the program outside gets to no file.
        "art" if args.words.first().is_some_and(|w| !w.text.contains("://")) => {
            args.at_most(1)?;
            let file = ctx.find(&ctx.whole(&args.words.remove(0).text)).await?;
            let input = streams::Files::large(ctx, &file)?;
            return outside(ctx, args, Some(input)).await;
        }
        "ask" => return Box::pin(crate::stan::ask(ctx, args.flags, args.words, input)).await,
        "art" | "get" | "patch" | "cpio" | "finger" | "whois" | "irc" | "news" | "gopher" | "gemini" | "ftp" | "screen" | "press" | "floppy" | "part" => return outside(ctx, args, input).await,
        "cmp" => {
            args.at_most(2)?;
            let mut named = Vec::new();
            for w in &args.words {
                named.extend(one(ctx, w).await?);
            }
            let [a, b] = &named[..] else { return Err(format!("cmp: which two files? {}", args.usage())) };
            if let Some(f) = [a, b].iter().find(|f| f.is_folder()) {
                return Err(says(&f.path, &Fault::IsAFolder));
            }
            let Some((byte, line, end)) = more::cmp(ctx, &a.path, &b.path).await? else { return Ok(none()) };
            ctx.code(1);
            let (a, b) = (&args.words[0].text, &args.words[1].text);
            Ok(match end {
                _ if args.has('s') => none(),
                true => say(format!("{} ends after byte {byte}", if named[0].entry.size < named[1].entry.size { a } else { b })),
                false => say(format!("{a} {b} differ: byte {byte}, line {line}")),
            })
        }
        "expr" => {
            let said = more::expr(&args.texts()).await.inspect_err(|_| ctx.port.borrow_mut().failure = Some(2))?;
            if matches!(said.as_str(), "" | "0") {
                ctx.code(1);
            }
            Ok(say(said))
        }
        "touch" => {
            // -c: none is made, and there is no other use of it here.
            let makes = !args.has('c');
            if args.words.is_empty() {
                return Err(format!("touch: which file? {}", args.usage()));
            }
            for w in &args.words {
                let whole = ctx.whole(&w.text);
                let touch = async { if w.text.is_empty() && makes { Err(NO_NAME.into()) } else if makes && ctx.look(&whole).await?.is_none() { ctx.write(&whole, 0, Vec::new()).await } else { Ok(()) } };
                touch.await.unwrap_or_else(|why| ctx.fault(why));
            }
            Ok(none())
        }
        "uniq" => {
            Ok(Uniq::on(ctx, read_from(ctx, &args, input).await?, &args.letters()))
        }
        "cut" => {
            let how = filters::cut_how(&args.flags, &args.usage())?;
            Ok(Cut::on(read_from(ctx, &args, input).await?, how))
        }
        "tr" => {
            let options = args.letters();
            let input = input.ok_or_else(|| format!("tr: works on what comes through a pipe. {}", args.usage()))?;
            Tr::on(input, &options, &args.texts(), &args.usage())
        }
        "tee" => {
            let append = args.has('a');
            let input = input.ok_or_else(|| format!("tee: takes what comes through a pipe. {}", args.usage()))?;
            Tee::on(ctx, input, append, &args.texts()).await
        }
        "clip" => {
            if input.is_none() && args.words.is_empty() {
                let text = ctx.port.borrow().clipboard.clone();
                return Ok(tools::raw(text));
            }
            let (mut from, mut all) = (read_from(ctx, &args, input).await?, Vec::new());
            while let Some(batch) = from.next().await? {
                all.extend(batch.bytes());
                if all.len() > marks::MOST {
                    return Err(format!("clip: takes up to {}", text::size(marks::MOST as u64)));
                }
                pause().await;
            }
            if ctx.guard.as_ref().is_some_and(|g| g.has_key()) {
                return Err(format!("clip: {}", crate::guard::WAS_KEY));
            }
            ctx.port.borrow_mut().clipboard = text::decode(&all);
            Ok(none())
        }
        "find" => find(ctx, args).await,
        "du" => {
            let starts = starts(ctx, &args.words).await?;
            let depth = args.value('d').map(|n| n.parse().map_err(|_| format!("du: -d {n} isn't a number"))).transpose()?;
            let how = filters::Shows { depth: if args.has('s') { 0 } else { depth.unwrap_or(usize::MAX) }, files: args.has('a'), total: args.has('c'), kilobytes: args.has('k') };
            Ok(Fixed::of(filters::du(ctx, starts, how).await?))
        }
        "history" => {
            args.at_most(1)?;
            let found = ctx.look(history::FILE).await?;
            if args.has('c') {
                ctx.port.borrow_mut().forgets = true;
                if let Some(f) = found {
                    ctx.remove(&f.path).await?;
                }
                return Ok(none());
            }
            let last = args.words.first().map(|w| text::number(&w.text).ok_or_else(|| format!("{} isn't a number", w.text))).transpose()?;
            let all = match found {
                Some(f) => Files::of(ctx, vec![f])?,
                None => none(),
            };
            Ok(match last {
                Some(n) => Tail::on(all, n as usize),
                None => all,
            })
        }
        "wc" => {
            wc(ctx, args, input, last).await
        }
        "columns" => {
            args.at_most(1)?;
            columns(ctx, args).await
        }
        "echo" => {
            let options: Vec<&str> = args.words.iter().take_while(|w| !w.quoted && w.text.strip_prefix('-').is_some_and(|o| !o.is_empty() && o.chars().all(|c| "neE".contains(c)))).map(|w| w.text.as_str()).collect();
            let (n, options) = (options.len(), options.concat());
            let mut text = args.texts()[n..].join(" ");
            if options.contains('e') {
                text = tools::unescape(&text);
            }
            if options.contains('n') {
                return Ok(tools::raw(text));
            }
            Ok(if text.contains('\n') { tools::raw(text + "\n") } else { say(text) })
        }
        "cp" | "mv" => copy(ctx, args, input).await,
        "rm" => rm(ctx, args, input).await,
        "mkdisk" => return make_disk(ctx, args).await,
        "unzip" => return unzip(ctx, args).await,
        "gzip" | "gunzip" | "zcat" => return gzip(ctx, args, input).await,
        "tar" => return tar(ctx, args, input).await,
        "zip" => return zip(ctx, args).await,
        "scp" => {
            let words: Vec<_> = args.words.iter().map(|w| w.text.clone()).collect();
            let local = if crate::scp::is_from_here(&words)? { files(ctx, &args.words[..words.len() - 1]).await? } else { Vec::new() };
            return crate::scp::scp(ctx, args.flags, words, local).await;
        }
        "curl" | "wget" => return crate::fetch::start(ctx, command, args.flags, args.words.into_iter().map(|w| w.text).collect(), input).await,
        "tftp" => return Box::pin(crate::query::tftp(ctx, args.words)).await,
        "hdimage" => {
            args.at_most(2)?;
            return outside(ctx, args, input).await;
        }
        "mkdir" => {
            // Whose it is and who may do what: nothing to be told here.
            let whole = args.has('p');
            if args.words.is_empty() {
                return Err(format!("mkdir: which name? {}", args.usage()));
            }
            for w in &args.words {
                let path = ctx.whole(&w.text);
                let make = async {
                    if w.text.is_empty() {
                        return Err(NO_NAME.into());
                    }
                    for (i, _) in path.match_indices('/').skip(1).filter(|_| whole).chain([(path.len(), "")]) {
                        if !whole || !ctx.look(&path[..i]).await?.is_some_and(|f| f.is_folder()) {
                            ctx.make_folder(&path[..i]).await.map_err(|f| says(&path[..i], &f))?;
                        }
                    }
                    Ok(())
                };
                make.await.unwrap_or_else(|why: String| ctx.fault(why));
            }
            Ok(none())
        }
        "df" => {
            args.at_most(1)?;
            let others = if args.words.is_empty() { others(ctx).await } else { Vec::new() };
            if others.is_empty() {
                return Ok(say(room(ctx, ctx.whole(args.words.first().map_or("", |w| &w.text))).await?.join(" ")));
            }
            let mut all = vec![(room(ctx, "/".into()).await?, String::from("/"))];
            let mut silent = Vec::new();
            for path in others {
                // One that doesn't answer says nothing about the others.
                match room(ctx, path.clone()).await {
                    Ok(room) => all.push((room, path::shown(&path))),
                    Err(why) => silent.push(why),
                }
            }
            let full = all.iter().map(|(room, path)| format!("{}  {path}", room.join(" "))).collect();
            let mut lines = fit::table(ctx, full, &[Column::Left, Column::Extra(1), Column::Name], 20, |i| {
                let ([free, of], path) = all[i].clone();
                vec![free, of, path]
            });
            lines.extend(silent);
            Ok(say_all(lines))
        }
        "usb" => {
            args.at_most(0)?;
            usb(ctx).await
        }
        "eject" => eject(ctx, args.name()).await,
        "format" => {
            args.at_most(1)?;
            crate::disks::format(ctx, args.name(), args.value('t').map(String::from), args.value('n').map(String::from)).await
        }
        "mount" => Ok(say_all(crate::share::mount(ctx, args.value('u').map(String::from), args.has('k'), args.words.into_iter().map(|w| w.text).collect()).await?)),
        "umount" => {
            Ok(say(crate::share::umount(ctx, args.name()).await?))
        }
        "home" => {
            crate::home::home(ctx, &args.texts()).await
        }
        "bootdisk" => {
            args.at_most(1)?;
            crate::bootdisk::bootdisk(ctx, args.name()).await
        }
        "grow" => {
            args.at_most(0)?;
            grow(ctx).await
        }
        // As others type it: `shutdown -h now`, and `shutdown -r now`.
        "poweroff" if !args.has('r') => {
            if !matches!(args.texts()[..], [] | ["now"]) {
                return Err(format!("poweroff: only at once. {}", args.usage()));
            }
            power_off(ctx).await
        }
        "reboot" | "poweroff" => {
            // `shutdown -r now`
            args.at_most(if args.has('r') || command == "reboot" { 1 } else { 0 })?;
            let is_previous = command == "reboot" && args.name().as_deref() == Some("previous");
            if command == "reboot" && !is_previous && !args.words.is_empty() && !args.has('r') {
                return Err(format!("reboot: only previous can stand behind it. {}", args.usage()));
            }
            // Unless somebody asked for just that from elsewhere.
            if ctx.sure && !ctx.elsewhere {
                return Err("reboot: not in a script, it might never end".into());
            }
            if !may_lose(ctx, "reboot", &["Not now", "Restart anyway"]).await? {
                return Ok(none());
            }
            if is_previous {
                return menus::wish(ctx, Wish::Previous).await;
            }
            ctx.world(|w| w.restart()).await.map_err(|f| format!("reboot: {f}"))?;
            Ok(say("It restarts"))
        }
        "run" => start(ctx, args, input).await,
        "freeze" => {
            args.at_most(0)?;
            let frozen = ctx.now(|w| w.freeze()).await;
            frozen.map(|()| none()).map_err(|_| "freeze: nothing is running".into())
        }
        "disk" => {
            args.at_most(if args.has('e') { 0 } else { 1 })?;
            let guest = ctx.now(|w| w.guest()).await.ok_or("disk: nothing is running")?;
            let Disks { count, drives } = ctx.now(|w| w.disks()).await.ok_or_else(|| format!("disk: {} has nothing to change", guest.title))?;
            let name = |i: usize| if drives.len() > 1 { format!("drive {}", i + 1) } else { "the drive".into() };
            let number = args.name();
            if number.is_none() && !args.has('e') {
                if args.has('d') {
                    return Err(format!("disk: which one into it? {}", args.usage()));
                }
                let line = |(i, d): (usize, &Option<usize>)| {
                    let (disk, why) = d.map_or(("-e".into(), "empty".into()), |d| (format!("{}", d + 1), format!("of {count}")));
                    if drives.len() > 1 { format!("disk -d {} {disk}  # {why}, in drive {}", i + 1, i + 1) } else { format!("disk {disk}  # {why}") }
                };
                return Ok(say_all(drives.iter().enumerate().map(line)));
            }
            let drive = args.value('d').map_or(Some(1), |d| d.parse().ok()).filter(|n| (1..=drives.len()).contains(n)).map_or_else(|| ctx.misused(format!("disk: a drive from 1 to {}", drives.len())), Ok)? - 1;
            let Some(number) = number else {
                ctx.now(move |w| w.insert_disk(drive, None)).await.map_err(|_| format!("disk: {} can't be empty", name(drive)))?;
                return Ok(say(format!("Nothing is in {}", name(drive))));
            };
            let wanted = number.parse::<usize>().ok().filter(|n| (1..=count).contains(n)).map_or_else(|| ctx.misused(format!("disk: a number from 1 to {count}")), Ok)?;
            ctx.now(move |w| w.insert_disk(drive, Some(wanted - 1))).await.map_err(|f| format!("disk: {f}"))?;
            Ok(say(format!("Disk {wanted} of {count} is in {}", name(drive))))
        }
        "reset" => {
            args.at_most(0)?;
            let new_disk = args.has('n');
            ctx.now(move |w| w.reset(new_disk)).await.map_err(|_| "reset: nothing is running")?;
            Ok(none())
        }
        "menu" | "mode" | "geometry" | "shape" | "overlay" | "port" | "fast" | "rewind" | "pads" | "option" | "button" | "output" | "cpu" => Box::pin(menus::run(ctx, command, args)).await,
        // These are large, and every command within a command would have the room for them on its stack.
        "dial" => Box::pin(crate::dial::dial(ctx, args.words.into_iter().map(|w| w.text).collect(), last)).await,
        "telnet" => Box::pin(crate::call::telnet(ctx, args.flags, args.words, None)).await.map(|()| none()),
        "allow" => allow(ctx, &args.texts()).await,
        "bluetooth" => Ok(say_all(crate::bluetooth::bluetooth(ctx, &args.texts()).await?)),
        "wifi" => Ok(say_all(crate::wifi::wifi(ctx, &args.texts()).await?)),
        "ssh" => match Box::pin(crate::call::ssh(ctx, args.flags.clone(), args.words.clone(), input, last, None)).await? {
            Some(input) => Ok(input),
            None => crate::ssh::ssh(ctx, &args.texts()).await,
        },
        "open" if !args.words.is_empty() || args.has('a') => {
            args.at_most(1)?;
            let address = args.texts().first().copied();
            match args.value('a') {
                Some(name) => Box::pin(crate::links::set(ctx, name, address)).await,
                None => Box::pin(crate::links::open(ctx, address.unwrap_or_default())).await,
            }
        }
        "open" => {
            let open = ctx.now(|w| w.opened()).await;
            let programs: Vec<(String, String, String)> = ctx.port.borrow().rack.borrow().all.iter().rev().map(|o| (o.title.clone(), o.state().into(), format!("go {}", o.number))).collect();
            if open.is_empty() && programs.is_empty() {
                return Ok(say("Nothing is open. run starts a game or an app."));
            }
            let programs = fit::table(ctx, programs.iter().map(|(title, state, n)| format!("{title}: {state}, {n}")).collect(), &[Column::Name, Column::Extra(1), Column::Left], 16, |i| {
                let (title, state, n) = programs[i].clone();
                vec![title, state, n]
            });
            let programs = programs.into_iter().map(|p| Thing::Row(text::line(Ink::Normal, p), None));
            Ok(Fixed::of(open.into_iter().map(|o| {
                let entry = Entry { name: path::name(&o.folder).into(), kind: Kind::Folder, size: 0, time: 0 };
                let note = format!("{}{}", o.what, if o.front { ", in front" } else if o.whole { "" } else { ", on the card" });
                Thing::Entry(Found { note: Some(note), ..Found::new(o.folder, entry) })
            }).chain(programs)))
        }
        "go" => {
            go(ctx, args.name()).await
        }
        "save" | "load" => places(ctx, args).await,
        "stop" => {
            if let Some(name) = args.name()
                && let Meant::Program(one) = meant(ctx, "stop", &name).await?
            {
                return Ok(crate::tasks::end(ctx, "stop", one, false).await?.map_or(none(), say));
            }
            let title = match args.name() {
                None => {
                    let title = ctx.now(|w| w.guest()).await.ok_or("stop: nothing is running")?.title;
                    ctx.now(|w| w.end()).await.map_err(|f| format!("{title}: {f}"))?;
                    title
                }
                Some(name) => {
                    let Open { id, title, .. } = opened(ctx, "stop", &name).await?;
                    ctx.now(move |w| w.close(id)).await.map_err(|f| format!("{title}: {f}"))?;
                    title
                }
            };
            Ok(say(format!("{title} ended. Its state is kept.")))
        }
        "set" => settings::set(ctx, &args.words).await,
        "about" => {
            args.at_most(0)?;
            Ok(say_all(ABOUT.lines().map(String::from)))
        }
        "intro" => {
            args.at_most(0)?;
            if let Some(guest) = ctx.now(|w| w.guest()).await.filter(|g| !g.frozen) {
                return Err(format!("intro: {} has the screen. freeze stops it for a while", guest.title));
            }
            ctx.now(|w| w.intro()).await;
            Ok(none())
        }
        "saver" => saver(ctx, &args).await,
        "receive" => {
            args.at_most(0)?;
            ctx.port.borrow_mut().receiver = true;
            ctx.now(|w| w.receive(true)).await;
            let mut said = String::new();
            while let Some(words) = ctx.now(|w| w.receiving()).await {
                if words != said {
                    ctx.status(format!("{words} Super+F10 or Escape ends it."));
                    said = words;
                }
                pause().await;
            }
            let mut port = ctx.port.borrow_mut();
            (port.receiving, port.receiver) = (None, false);
            Ok(say("No pictures from the network any more."))
        }
        "seq" => tools::seq(args.has('w'), args.value('s').map(String::from), &args.texts()),
        "printf" => Ok(tools::raw(tools::printf(&args.texts())?)),
        "basename" | "dirname" => {
            args.at_most(1 + (command == "basename") as usize)?;
            let words = args.texts();
            let whole = words.first().ok_or_else(|| format!("{command}: which path? {}", args.usage()))?;
            let typed = if whole.len() > 1 { whole.trim_end_matches('/') } else { whole };
            Ok(say(match (command, typed.rfind('/')) {
                ("dirname", None) => ".",
                ("dirname", Some(0)) => "/",
                ("dirname", Some(i)) => &typed[..i],
                _ => {
                    let name = path::name(typed);
                    words.get(1).and_then(|end| name.strip_suffix(end)).filter(|n| !n.is_empty()).unwrap_or(name)
                }
            }))
        }
        "date" => {
            args.at_most(1)?;
            let pattern = args.texts().first().map(|p| p.strip_prefix('+').map(String::from).ok_or_else(|| format!("date: {p}: how to show it begins with a +. {}", args.usage()))).transpose()?;
            let (mut now, mut zone) = ctx.now(|w| (w.now(), w.zone())).await;
            if args.has('u') {
                zone = Zone::Utc;
            }
            let other = args.value('d');
            if let Some(file) = args.value('r') {
                now = ctx.find(&ctx.whole(file)).await?.entry.time;
            } else if now == 0 && other.is_none_or(when::needs_clock) {
                return Err("date: the clock isn't set. The router tells the time, if it knows it".into());
            }
            if let Some(text) = other {
                now = when::when(text, now, zone).ok_or_else(|| format!("date: -d {text}: isn't a time. 2026-12-31 18:00, yesterday, '3 days ago', @0"))?;
            }
            let usual = if args.has('I') { "%F" } else { "%F %H:%M %Z" };
            Ok(say(when::date(pattern.as_deref().unwrap_or(usual), now, zone)?))
        }
        "zone" => zone(ctx, &args).await,
        "sound" => sound(ctx, &args).await,
        "clear" => {
            args.at_most(0)?;
            ctx.out(Out::Clear);
            ctx.port.borrow_mut().shows_key = false;
            Ok(none())
        }
        _ => {
            args.at_most(1)?;
            crate::help::help(ctx, args.texts().first().copied()).await
        }
    }
}

/// Somebody is in front of a screen that has what the command says.
pub fn is_seen(ctx: &Ctx) -> bool {
    ctx.screen && !ctx.elsewhere
}

/// Nobody can turn pages in a file or a pipe: all of it goes there.
/// What the shell knows itself needs no other file. All else is in the manual, and that is beside the kernel.
async fn manual(ctx: &Ctx, args: Args) -> Res<Input> {
    let name = args.texts().join(" ");
    let word = args.value('k').map(String::from);
    if word.is_none() && table::find(&name).or_else(|| table::other(&name).map(|o| o.1)).is_some() {
        return crate::help::help(ctx, Some(&name)).await;
    }
    let why = match crate::errand::here::run(ctx, "man", args.flags, args.words, None).await {
        Ok(input) => return Ok(input),
        Err(why) => why,
    };
    if let Some(word) = word {
        let mut lines = crate::help::named(&word, ctx.columns);
        // Without the pages the commands are still there.
        if lines.is_empty() || !why.contains(crate::errand::FILE) {
            return Err(why);
        }
        lines.push(text::line(Ink::Dim, why));
        return Ok(Fixed::of(lines.into_iter().map(|l| Thing::Row(l, None))));
    }
    if name.is_empty() { Err(why) } else { crate::help::help(ctx, Some(&name)).await.map_err(|_| why) }
}

async fn page_by_page(ctx: &Ctx, name: String, input: Input, how: less::How) -> Res<Input> {
    if is_seen(ctx) { less::less(ctx, name, input, how).await.map(|()| none()) } else { Ok(input) }
}

/// Shows one now, whatever is set.
async fn saver(ctx: &Ctx, args: &Args) -> Res<Input> {
    args.at_most(1)?;
    let Some(setting) = ctx.now(|w| w.setting("saver")).await else { return Err("saver: there is none here".into()) };
    let name = match args.texts().first() {
        Some(typed) => *setting.words.iter().find(|w| w.eq_ignore_ascii_case(typed)).map_or_else(|| ctx.misused(format!("saver: {typed}: there is no such one. There are {}", setting.words[1..].join(" "))), Ok)?,
        None => setting.words.get(setting.value as usize).copied().unwrap_or("off"),
    };
    if name == "off" {
        return Err(match args.texts().is_empty() {
            true => "saver: it is off. saver stars shows one, set saver stars has it come by itself".into(),
            false => "saver: set saver off switches it off".into(),
        });
    }
    if let Some(guest) = ctx.now(|w| w.guest()).await.filter(|g| !g.frozen) {
        return Err(format!("saver: {} has the screen. freeze stops it for a while", guest.title));
    }
    ctx.now(move |w| w.saver(name)).await;
    Ok(none())
}

/// Lets somebody hear what events sound like.
async fn sound(ctx: &Ctx, args: &Args) -> Res<Input> {
    args.at_most(1)?;
    let name = args.name().map(|n| n.to_lowercase());
    let events = match name.as_deref() {
        None => {
            ctx.out(Out::Buttons(Event::ALL.iter().map(|e| e.name()).chain(TONES).map(|name| (name.into(), format!("sound {name}"))).collect()));
            return Ok(none());
        }
        // To see whether left is left, and what the speaker can do.
        Some(typed) if let Some(tone) = TONES.into_iter().find(|t| *t == typed) => {
            ctx.now(move |w| w.tone(tone)).await;
            return Ok(none());
        }
        Some("all") => Vec::from(Event::ALL),
        Some(name) => Vec::from([Event::from_name(name).map_or_else(|| ctx.misused(format!("sound: {name}: there is no such one. sound shows them all")), Ok)?]),
    };
    let several = events.len() > 1;
    for event in events {
        if several {
            ctx.out(Out::Lines(vec![text::line(Ink::Normal, event.name())]));
        }
        ctx.now(move |w| w.sound(event, true)).await;
        if several {
            // The longest one takes that.
            const NEXT: u64 = 1_900_000;
            let end = ctx.port.borrow().now + NEXT;
            poll_fn(|_| if ctx.port.borrow().now >= end { Ready(()) } else { Pending }).await;
        }
    }
    Ok(none())
}

/// Shows the zone, or sets it.
async fn zone(ctx: &Ctx, args: &Args) -> Res<Input> {
    args.at_most(1)?;
    if let Some(w) = args.words.first() {
        let zone = Zone::parse(&w.text).ok_or_else(|| format!("zone: {} isn't known. {}", w.text, args.usage()))?;
        ctx.now(move |w| w.set_zone(zone)).await;
        // autoexec.sh may say it at every start.
        if !ctx.screen {
            return Ok(none());
        }
    }
    let (now, zone) = ctx.now(|w| (w.now(), w.zone())).await;
    let named = Zone::NAMED.iter().find(|n| n.1 == zone);
    let time = if now == 0 { "the clock isn't set".into() } else { when::date("%H:%M %Z", now, zone)? };
    let words = named.map_or_else(|| format!("zone {zone}  # {time}"), |n| format!("zone {}  # {}{time}", n.0, if zone == Zone::Utc { String::new() } else { format!("{}, ", n.2) }));
    if !args.words.is_empty() || !ctx.screen {
        return Ok(say(words));
    }
    ctx.out(Out::Lines(vec![text::line(Ink::Normal, words), text::line(Ink::Dim, "Another one: zone +5:30")]));
    ctx.out(Out::Buttons(Zone::NAMED.iter().map(|n| (n.2.into(), format!("zone {}", n.0))).collect()));
    Ok(none())
}

/// The files of the words, with patterns in the last part of a path filled in. One that isn't there is told, and the others count; if there is none
/// at all, that is an error.
pub(crate) async fn files(ctx: &Ctx, words: &[Word]) -> Res<Vec<Found>> {
    Ok(every(ctx, words).await?.into_iter().flat_map(|e| e.1).collect())
}

/// The same with the word that each belongs to.
async fn every<'a>(ctx: &Ctx, words: &'a [Word]) -> Res<Vec<(&'a Word, Vec<Found>)>> {
    let (mut all, mut n, mut wrong) = (Vec::new(), 0, None);
    for (i, w) in words.iter().enumerate() {
        match one(ctx, w).await {
            Ok(some) => {
                n += some.len();
                few(n)?;
                all.push((w, some));
            }
            Err(why) if why == TOO_MANY => return Err(why),
            Err(why) => {
                // Perhaps they are one name.
                let name = words[i..].iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
                if i + 1 < words.len() && ctx.look(&ctx.whole(&name)).await.is_ok_and(|f| f.is_some()) {
                    return Err(format!("{why}. With spaces it needs quotes: \"{name}\""));
                }
                if let Some(before) = wrong.replace(why) {
                    ctx.fault(before);
                }
            }
        }
    }
    match wrong {
        Some(why) if all.is_empty() => Err(why),
        wrong => {
            wrong.into_iter().for_each(|why| ctx.fault(why));
            Ok(all)
        }
    }
}

/// The files of one word.
pub(crate) async fn one(ctx: &Ctx, w: &Word) -> Res<Vec<Found>> {
    if w.text.is_empty() {
        return Err(NO_NAME.into());
    }
    let whole = ctx.whole(&w.text);
    let (folder, pattern) = (path::parent(&whole), path::name(&whole));
    if w.quoted || !path::is_pattern(pattern) {
        return Ok(vec![ctx.find(&whole).await?]);
    }
    let fitting = ctx.list(folder).await?.into_iter().filter(|e| path::fits(pattern, &e.name) && (pattern.starts_with('.') || !path::is_hidden(&e.name)));
    let all: Vec<_> = fitting.take(MOST_FILES + 1).map(|e| Found::new(path::join(folder, &e.name), e)).collect();
    if all.is_empty() { Err(format!("{}: nothing fits in {folder}", w.text)) } else { Ok(all) }
}

/// What a command works on: files that were named, or else what comes through the pipe.
fn source(ctx: &Ctx, args: &Args, files: Vec<Found>, input: Option<Input>) -> Res<Input> {
    match input {
        _ if !files.is_empty() => Files::of(ctx, files),
        Some(input) => Ok(input),
        None => Err(format!("{}: which file? {}", args.command, args.usage())),
    }
}

/// Each file alone; `-` is what comes through the pipe.
async fn each(ctx: &Ctx, args: &Args, input: Option<Input>, most: usize) -> Res<Vec<Input>> {
    let mut input = input;
    let mut all = Vec::new();
    for w in &args.words {
        if w.text == "-" && !w.quoted {
            all.push(input.take().ok_or_else(|| format!("{}: - is the pipe, and there is none", args.command))?);
            continue;
        }
        for f in one(ctx, w).await? {
            all.push(Files::of(ctx, vec![f])?);
        }
    }
    if all.is_empty() {
        all.extend(input);
    }
    match all.len() {
        0 => Err(format!("{}: which file? {}", args.command, args.usage())),
        n if n > most.min(100) => Err(format!("{}: too many files. {}", args.command, args.usage())),
        _ => Ok(all),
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
        few(all.len())?;
    }
    Ok(all)
}

pub(crate) async fn diff(ctx: &Ctx, args: Args, mut input: Option<Input>) -> Res<Input> {
    use crate::diff::{Form, How, Loose, Side, What};
    const AROUND: usize = 3;
    let mut sides = Vec::new();
    for w in &args.words {
        let what = if w.text == "-" && !w.quoted {
            What::Pipe(input.take().ok_or("diff: - is the pipe, and there is none")?)
        } else {
            let mut found = one(ctx, w).await?;
            found.pop().filter(|_| found.is_empty()).map(What::There).ok_or_else(|| format!("diff: {}: more than one file", w.text))?
        };
        sides.push(Side { name: w.text.clone(), what });
    }
    let mut sides = sides.into_iter();
    let (Some(a), Some(b)) = (sides.next(), sides.next()) else { return Err(format!("diff: which two files? {}", args.usage())) };
    let mut form = Form::Normal;
    let mut typed = String::new();
    for (option, value) in &args.flags {
        let around = || value.parse().map_err(|_| format!("diff: -{option} how many lines?"));
        form = match option {
            'u' => Form::Unified(AROUND),
            'U' => Form::Unified(around()?),
            'c' => Form::Context(AROUND),
            'C' => Form::Context(around()?),
            'e' => Form::Ed,
            _ => form,
        };
        typed += &format!(" -{option}{value}");
    }
    let has = |c| args.has(c);
    let loose = Loose { blanks: has('b'), all: has('w'), fold: has('i') };
    Ok(crate::diff::diff(ctx, a, b, How { form, loose, quick: has('q'), same: has('s'), deep: has('r'), new: has('N'), typed }))
}

async fn ls(ctx: &Ctx, mut args: Args) -> Res<Input> {
    // One a line is what a pipe gets anyway, and sizes are always for people.
    let options = args.letters();
    let (long, hidden) = (options.contains('l'), options.contains(['a', 'A']));
    if args.words.is_empty() {
        args.words.push(Word { text: ".".into(), quoted: false });
    }
    let by = if options.contains('t') { By::Time } else { By::Size };
    let sorted = options.contains(['t', 'S', 'r']);
    // Rows have no size and no time any more: they are in order before.
    let deep = options.contains('R');
    let in_order = |some: &mut Vec<Entry>| {
        if (long || deep) && sorted {
            some.sort_by_key(|e| if options.contains('t') { u64::MAX - e.time } else if options.contains('S') { u64::MAX - e.size } else { 0 });
            if options.contains('r') {
                some.reverse();
            }
        }
    };
    let mut all = Listed::default();
    let mut folders = Vec::new();
    let named_ls = |why| format!("ls: {why}");
    for (w, found) in every(ctx, &args.words).await? {
        // What fits a pattern is shown itself, a folder that was named is opened.
        let named = w.quoted || !path::is_pattern(path::name(&w.text));
        let mut some = Vec::new();
        for f in found {
            // A .zip is a game; with a stroke behind it what is in it is meant.
            let opens = f.is_folder() || f.entry.kind == Kind::Game && w.text.to_ascii_lowercase().ends_with(".zip/");
            if named && opens && deep {
                folders.push((w.text.clone(), f.path));
            } else if named && opens && !options.contains('d') {
                let mut inside = match ctx.list(&f.path).await {
                    Ok(inside) => inside,
                    Err(why) if args.words.len() > 1 => {
                        ctx.fault(why);
                        continue;
                    }
                    Err(why) => return Err(why),
                };
                inside.retain(|e| hidden || !path::is_aside(&f.path, &e.name));
                in_order(&mut inside);
                all.add(&f.path, inside).map_err(named_ls)?;
                // For people, not for scripts.
                if ctx.screen {
                    let path = f.path.clone();
                    all.remarks.extend(ctx.world(move |w| w.remarks(&path)).await.unwrap_or_default());
                }
            } else {
                // The folder itself, as it was typed.
                if named && f.is_folder() {
                    all.add(&ctx.folder, vec![Entry { name: w.text.clone(), ..f.entry }]).map_err(named_ls)?;
                } else {
                    // With its folder, for whoever goes on with the name.
                    let folder = w.text.rfind('/').filter(|_| !ctx.screen).map_or("", |i| &w.text[..=i]);
                    some.push(Entry { name: format!("{folder}{}", f.entry.name), ..f.entry });
                }
            }
        }
        // They are all in one folder.
        in_order(&mut some);
        let folder = if ctx.screen { ctx.whole(&w.text) } else { path::join(&ctx.folder, "") };
        all.add(path::parent(&folder), some).map_err(named_ls)?;
    }
    folders.reverse();
    while let Some((title, path)) = folders.pop() {
        let mut inside = match ctx.list(&path).await {
            Ok(inside) => inside,
            Err(why) => {
                ctx.fault(why);
                continue;
            }
        };
        inside.retain(|e| hidden || !path::is_aside(&path, &e.name));
        in_order(&mut inside);
        let below = inside.iter().rev().filter(|e| e.kind == Kind::Folder);
        folders.extend(below.map(|e| (path::join(&title, &e.name), path::join(&path, &e.name))));
        few(folders.len())?;
        all.below(&title, &path, inside).map_err(named_ls)?;
    }
    if long {
        all.long(ctx.width(), ctx.now(|w| w.zone()).await);
    }
    if long || deep || !sorted {
        return Ok(all.on());
    }
    let (named, reverse) = (!options.contains(['t', 'S']), options.contains('r'));
    let key = if named { Key::by(By::Name, reverse) } else { Key::by(by, reverse != (by == By::Size)) };
    Ok(Sort::on(all.on(), Order { keys: vec![key], reverse: key.reverse, ..Order::default() }))
}

/// Files and folders that `find` and `du` begin with, named as they were typed; nothing typed: the folder one is in.
pub async fn starts(ctx: &Ctx, words: &[Word]) -> Res<Vec<Found>> {
    let mut all = Vec::new();
    for (w, found) in every(ctx, words).await? {
        let named = w.quoted || !path::is_pattern(path::name(&w.text));
        for mut f in found {
            let folder = w.text.rfind('/').map_or("", |i| &w.text[..=i]);
            f.entry.name = if named { w.text.clone() } else { format!("{folder}{}", f.entry.name) };
            all.push(f);
        }
    }
    if words.is_empty() {
        let mut here = ctx.find(&ctx.folder).await?;
        here.entry.name = ".".into();
        all.push(here);
    }
    Ok(all)
}

/// The same for what reads files: nothing typed is none, not the folder one is in.
async fn starts_of(ctx: &Ctx, words: &[Word]) -> Res<Vec<Found>> {
    if words.is_empty() { Ok(Vec::new()) } else { starts(ctx, words).await }
}

/// `+5`: more, `-5`: less.
fn signed(value: &str) -> (core::cmp::Ordering, &str) {
    use core::cmp::Ordering::{Equal, Greater, Less};
    match value.split_at_checked(1) {
        Some(("+", n)) => (Greater, n),
        Some(("-", n)) => (Less, n),
        _ => (Equal, value),
    }
}

/// `( )` inside each other.
const DEEPEST: usize = 20;

fn unknown_test(option: &str) -> String {
    format!("find: there is no {option}. {}", table::how_to("find"))
}

/// The tests of `find`: `-o` is looser than what only stands beside each other.
fn tests<'a>(ctx: &'a Ctx, rest: &'a mut Peekable<vec::IntoIter<Word>>, wanted: &'a mut Wanted, depth: usize) -> Pin<Box<dyn Future<Output = Res<Test>> + 'a>> {
    Box::pin(async move {
        let mut any = vec![Vec::new()];
        let mut not = false;
        while let Some(w) = rest.next_if(|w| depth == 0 || w.text != ")") {
            let option = w.text.as_str();
            if option.starts_with('-') && !table::find("find").is_some_and(|c| c.option(option).is_some()) {
                return Err(unknown_test(option));
            }
            let mut test = match option {
                "-o" | "-or" if !not && any.last().is_some_and(|all| !all.is_empty()) => {
                    any.push(Vec::new());
                    continue;
                }
                "-a" | "-and" => continue,
                "!" | "-not" => {
                    not = !not;
                    continue;
                }
                "(" if depth < DEEPEST => {
                    let inner = tests(ctx, rest, wanted, depth + 1).await?;
                    rest.next().ok_or("find: ) is missing")?;
                    inner
                }
                // Names are taken as whole ones by xargs.
                "-print" | "-print0" => {
                    wanted.prints = true;
                    Test::Print
                }
                "-prune" => Test::Prune,
                "-empty" => Test::Size(core::cmp::Ordering::Equal, 0, 1),
                "-name" | "-iname" | "-path" | "-size" | "-mtime" | "-newer" | "-type" | "-maxdepth" | "-mindepth" => {
                    let value = rest.next().map(|w| w.text).ok_or_else(|| format!("find: {option} what? {}", table::how_to("find")))?;
                    let wrong = |like: &str| format!("find: {option} {value} isn't like {like}");
                    let (order, n) = signed(&value);
                    match option {
                        "-name" | "-iname" => Test::Name(value),
                        "-path" => Test::Path(value),
                        "-size" => {
                            let (digits, unit) = [('c', 1), ('k', 1 << 10), ('M', 1 << 20), ('G', 1 << 30)].iter().find_map(|(c, unit)| n.strip_suffix(*c).map(|d| (d, *unit))).unwrap_or((n, 512));
                            Test::Size(order, digits.parse().map_err(|_| wrong("+100k"))?, unit)
                        }
                        "-mtime" => Test::Days(order, n.parse().map_err(|_| wrong("-7"))?, ctx.now(|w| w.now()).await),
                        "-newer" => Test::Newer(ctx.find(&ctx.whole(&value)).await?.entry.time),
                        "-type" if value == "f" || value == "d" => Test::Folder(value == "d"),
                        "-type" => return Err(wrong("f or d")),
                        _ => {
                            let n = value.parse().map_err(|_| wrong("2"))?;
                            if option == "-maxdepth" { wanted.deepest = Some(n) } else { wanted.least = n }
                            continue;
                        }
                    }
                }
                _ => return Err(unknown_test(option)),
            };
            if core::mem::take(&mut not) {
                test = Test::Not(Box::new(test));
            }
            any.last_mut().ok_or("find")?.push(test);
        }
        // Options that go for all of it leave nothing behind.
        if not || any.len() > 1 && any.iter().any(Vec::is_empty) || depth > 0 && any[0].is_empty() {
            return Err("find: a test is missing beside !, -o or ( )".into());
        }
        Ok(Test::Any(any.into_iter().map(Test::All).collect()))
    })
}

async fn find(ctx: &Ctx, mut args: Args) -> Res<Input> {
    let mut wanted = Wanted::default();
    let is_test = |w: &Word| !w.quoted && w.text.len() > 1 && w.text.starts_with('-') || matches!(w.text.as_str(), "!" | "(");
    let first = args.words.iter().position(is_test).unwrap_or(args.words.len());
    let mut rest = args.words.split_off(first).into_iter().peekable();
    wanted.test = Some(tests(ctx, &mut rest, &mut wanted, 0).await?);
    let mut starts = starts(ctx, &args.words).await?;
    if args.words.is_empty() {
        // Its entries are named without it.
        starts.iter_mut().for_each(|f| f.entry.name.clear());
    }
    Ok(Find::on(ctx, starts, wanted))
}

async fn cd(ctx: &Ctx, args: Args) -> Res<Input> {
    let target = ctx.whole(args.name().as_deref().unwrap_or("~"));
    // Every part, so that the prompt has the names as they are written on the card.
    let mut real = String::from("/");
    for part in target.split('/').filter(|p| !p.is_empty()) {
        let found = ctx.find(&path::join(&real, part)).await?;
        if !found.is_folder() {
            return Err(says(&found.path, &Fault::NotAFolder));
        }
        real = found.path;
    }
    *ctx.moved.borrow_mut() = Some(real);
    Ok(none())
}

/// The folder with the sticks.
const STICKS: &str = "/usb";

/// The folders of all storage besides the card: on sticks, and in the network.
pub(crate) async fn others(ctx: &Ctx) -> Vec<String> {
    let nets = crate::share::all(ctx).await.into_iter().map(|m| path::join(NET, &m.name));
    sticks(ctx).await.iter().map(|name| path::join(STICKS, name)).chain(nets).collect()
}

/// The names of volumes on sticks.
async fn sticks(ctx: &Ctx) -> Vec<String> {
    ctx.now(|w| w.volumes()).await.into_iter().map(|v| v.name).filter(|n| !n.is_empty()).collect()
}

/// What is free, and of how much.
async fn room(ctx: &Ctx, path: String) -> Res<[String; 2]> {
    let p = path.clone();
    let room = ctx.world(move |w| w.room(&p)).await.map_err(|f| says(&path, &f))?;
    Ok([format!("{}{} free", if room.about { "about " } else { "" }, text::size(room.free)), format!("of {}", text::size(room.all))])
}

async fn usb(ctx: &Ctx) -> Res<Input> {
    let ((devices, most), volumes) = ctx.now(|w| (w.devices(), w.volumes())).await;
    if devices.is_empty() && volumes.is_empty() {
        return Ok(say("Nothing is plugged in."));
    }
    let sum: u32 = devices.iter().map(|d| d.milliamperes).sum();
    let name = |d: &flyback_home::Device| if d.name.is_empty() { "(without a name)".into() } else { d.name.clone() };
    let full = devices.iter().map(|d| {
        let takes = if d.milliamperes > 0 { format!(", up to {} mA", d.milliamperes) } else { String::new() };
        format!("{}: {}{takes}", name(d), d.speed)
    }).collect();
    let mut lines = fit::table(ctx, full, &[Column::Name, Column::Extra(2), Column::Extra(1)], 20, |i| vec![name(&devices[i]), devices[i].speed.into(), format!("{} mA", devices[i].milliamperes)]);
    if sum > most {
        lines.push(format!("Together they may take {sum} mA, the sockets deliver {most} mA: use a hub with a power supply."));
    }
    let place = |v: &flyback_home::Volume| if v.name.is_empty() { v.device.clone() } else { path::shown(&path::join(STICKS, &v.name)) };
    // Why one can't be used is for reading, not for a column.
    let (good, bad): (Vec<_>, Vec<_>) = volumes.into_iter().partition(|v| v.why.is_empty());
    let full = good.iter().map(|v| format!("{}  {} {}", place(v), text::size(v.bytes), v.kind)).collect();
    lines.extend(fit::table(ctx, full, &[Column::Name, Column::Left, Column::Extra(1)], 20, |i| vec![place(&good[i]), text::size(good[i].bytes), good[i].kind.clone()]));
    lines.extend(bad.iter().flat_map(|v| fit::hanging(ctx, format!("{}  {} {}: {}", place(v), text::size(v.bytes), v.kind, v.why), 2)));
    Ok(say_all(lines))
}

async fn eject(ctx: &Ctx, name: Option<String>) -> Res<Input> {
    let name = match name {
        // As it is, or as a path.
        Some(name) => path::name(name.trim_end_matches('/')).into(),
        None => match &sticks(ctx).await[..] {
            [] => return Err("eject: no stick is plugged in".into()),
            [one] => one.clone(),
            several => return Err(format!("eject: which one? {}", several.join(", "))),
        },
    };
    let n = name.clone();
    let names = ctx.world(move |w| w.eject(&n)).await.map_err(|f| format!("{name}: {f}"))?;
    if names.iter().any(|n| path::inside(&ctx.folder, &path::join(STICKS, n)).is_some()) {
        *ctx.moved.borrow_mut() = Some("/".into());
    }
    Ok(say(format!("{} can be pulled out", names.join(" and "))))
}

/// Waits until all is stored that was written: here, or on the card, on every stick and in the network.
async fn sync(ctx: &Ctx, words: &[Word]) -> Res<Input> {
    let mut all = Vec::new();
    for w in words {
        match ctx.find(&ctx.whole(&w.text)).await {
            Ok(found) => all.push(found.path),
            Err(why) => ctx.fault(why),
        }
    }
    if words.is_empty() {
        // One that doesn't work keeps nobody from storing the others.
        if let Err(why) = ctx.sync().await {
            ctx.fault(why);
        }
        all = others(ctx).await;
    }
    for path in all {
        ctx.status(format!("storing {}", path::shown(&path)));
        if let Err(why) = ctx.settle(&path).await {
            ctx.fault(why);
        }
    }
    Ok(none())
}

/// What apps may do. The first time each of them asks by itself.
async fn allow(ctx: &Ctx, words: &[&str]) -> Res<Input> {
    let usage = || Err(format!("allow: which app, and may it? {}", table::how_to("allow")));
    let (app, what, said) = match *words {
        [] | ["list"] => ("", None, ""),
        ["set", app, said] => (app, None, said),
        ["set", app, what, said] => match Use::ALL.into_iter().find(|u| u.word() == what) {
            Some(what) => (app, Some(what), said),
            None => return usage(),
        },
        _ => return usage(),
    };
    if !app.is_empty() {
        let may = match said {
            "yes" => Some(true),
            "no" => Some(false),
            "ask" => None,
            _ => return usage(),
        };
        let name = String::from(app);
        let n = name.clone();
        let is_tool = move |w: &mut dyn flyback_home::World| !w.door().passes.apps.iter().any(|a| path::same(&a.app, &n));
        let done = if ctx.now(is_tool).await && program::allow(ctx, app, what, may).await? { Ok(()) } else { ctx.now(move |w| {
            let passes = &mut w.door().passes;
            if passes.say_of_old_tool(&name, what, may) {
                return Ok(());
            }
            // Without a word all that it wants.
            let all: Vec<Use> = passes.rows().filter(|(a, u, _)| path::same(a, &name) && what.is_none_or(|w| w == *u)).map(|r| r.1).collect();
            if all.is_empty() { Err(Unsaid::Nobody) } else { all.into_iter().try_for_each(|u| passes.say(&name, u, may)) }
        }).await };
        match done {
            Ok(()) => {}
            Err(Unsaid::Nobody) => return Err(format!("allow: there is no app or program {app} that wants to do {}. allow shows them", what.map_or("anything", |_| "this"))),
            Err(Unsaid::Unseen) => return Err(format!("allow: {app} is by others and hasn't run yet: start it, then it asks")),
        }
    }
    let all = ctx.now(|w| {
        let passes = &w.door().passes;
        passes.rows().map(|(a, what, may)| (String::from(a), what, may)).chain(passes.tools().map(|p| (p.app.clone(), p.what, Some(p.may)))).collect::<Vec<_>>()
    });
    let all = all.await;
    let openers = ctx.now(|w| w.door().passes.openers.clone()).await;
    if all.is_empty() && openers.is_empty() {
        return Ok(say("No app wants the internet or your files."));
    }
    let width = all.iter().map(|a| &a.0).chain(openers.iter().map(|o| &o.1)).map(|a| a.chars().count() + 2).max().unwrap_or(0).max(10);
    let most = ctx.width().unwrap_or(usize::MAX);
    // What an app is asked for and the longest answer stand behind its name.
    let width = width.min(most.saturating_sub(10 + 12)).max(10);
    let asks = if most < width + 10 + 22 { "asks first" } else { "it asks the first time" };
    let row = |app: String, what: &str, may: String| Thing::Row([text::span(Ink::Normal, format!("{:<width$}{what:<10}", fit::middle(&app, width - 2))), text::span(Ink::Dim, may)].into(), None);
    Ok(Fixed::of(all.into_iter().map(|(app, what, may)| {
        let may = match may {
            Some(true) => "yes",
            Some(false) => "no",
            None => asks,
        };
        row(app, what.word(), may.into())
    }).chain(openers.into_iter().map(|(kind, app)| row(app, "opens", format!("{kind} links"))))))
}

/// The stick, the share or machine that a path belongs to, `None`: the card. Nothing can be renamed from one to the other.
async fn place(ctx: &Ctx, path: &str) -> Option<String> {
    for all in [STICKS, NET] {
        if let Some(rest) = path::inside(path, all) {
            return Some(path::join(all, rest.split('/').next().unwrap_or("")).to_lowercase());
        }
    }
    machine(ctx, path).await
}

async fn machine(ctx: &Ctx, path: &str) -> Option<String> {
    let folder = ctx.now(|w| w.guest()).await?.folder;
    path::inside(path, &folder).is_some().then_some(folder)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Over {
    #[default]
    Asks,
    Keeps,
    /// Only what is older is replaced.
    Newer,
}

/// Lines that are answers: `yes | cp -i a b`.
pub(crate) struct Answers(Lines, VecDeque<Thing>);

impl Answers {
    fn on(input: Input) -> Self {
        Self(Lines::on(input), VecDeque::new())
    }

    /// Nothing more to be read is a no.
    async fn yes(&mut self) -> Res<bool> {
        while self.1.is_empty() {
            match streams::things(&mut self.0).await? {
                Some(some) => self.1 = some.into(),
                None => return Ok(false),
            }
        }
        Ok(self.1.pop_front().is_some_and(|t| t.text().trim_start().starts_with(['y', 'Y'])))
    }
}

/// Which of the buttons it is; the first one is the yes, the second one the no.
pub(crate) async fn answer(ctx: &Ctx, answers: &mut Option<Answers>, question: String, buttons: &[&str]) -> Res<usize> {
    match answers {
        Some(a) => Ok(!a.yes().await? as usize),
        // A line from elsewhere: nobody is there to be asked.
        None if ctx.sure && ctx.elsewhere => Ok(1),
        None => Ok(ctx.ask(question, buttons).await),
    }
}

/// Files and bytes that were copied.
#[derive(Default)]
pub(crate) struct Done {
    pub files: usize,
    pub bytes: u64,
    pub told: u64,
    /// Replaces whatever is there.
    pub all: bool,
    /// How `cp` and `mv` were told to treat what is there.
    pub over: Over,
    /// When the one that is to go there was written.
    pub time: u64,
    /// Who says yes or no, if it comes through the pipe.
    pub answers: Option<Answers>,
    /// Reads what was written before the original goes.
    pub check: bool,
    /// Whoever copies stays when something doesn't work, and can say what is to be done.
    pub fresh: Option<Fresh>,
}

/// What was copied since the disk said the last time that it has all of it. When it was pulled out in between, that has to be done again.
#[derive(Default)]
pub(crate) struct Fresh {
    /// From where and to where; folders have no first one.
    all: Vec<(Option<String>, String)>,
    bytes: u64,
    /// A new file that is only there in part.
    begun: Option<String>,
}

impl Fresh {
    fn is_much(&self) -> bool {
        self.all.len() >= 100 || self.bytes >= 64 << 20
    }
}

/// The answers when something couldn't be copied, and how a job ends by the last one.
const TRY: &[&str] = &["Try again", "Leave it out", "Stop"];
pub(crate) const ENDED: &str = "stopped";

const PIECE: usize = 16 * 1024;
/// Of files that are copied: the longest that a card writes in one command. Each one costs it 2 ms beside its data.
const LARGE: usize = 256 * 1024;
/// To a share: each piece is a way there and back, however long. What comes from one is on its way before it is asked for.
const FAR: usize = 512 * 1024;

pub(crate) fn piece(to: &str) -> usize {
    if path::inside(to, NET).is_some() { FAR } else { LARGE }
}
/// So many bytes until it tells how far it is.
const TELL: u64 = 256 * 1024;

async fn copy(ctx: &Ctx, mut args: Args, input: Option<Input>) -> Res<Input> {
    let moves = args.command == "mv";
    // The last of them counts.
    let how = args.flags.iter().rfind(|f| matches!(f.0, 'f' | 'i' | 'n')).map(|f| f.0);
    let sure = how == Some('f') || ctx.sure && how != Some('i');
    let mut input = input;
    let answers = input.take_if(|_| how == Some('i') && args.words.len() > 1).map(Answers::on);
    let over = if how == Some('n') { Over::Keeps } else if args.has('u') { Over::Newer } else { Over::Asks };
    let Some(to) = args.words.pop() else { return Err(format!("{}: what and where to? {}", args.command, args.usage())) };
    if to.text.is_empty() {
        return Err(NO_NAME.into());
    }
    let mut from = files(ctx, &args.words).await?;
    from.extend(piped(args.command, input).await?);
    if from.is_empty() {
        return Err(format!("{}: where to? {}", args.command, args.usage()));
    }
    let whole = ctx.whole(&to.text);
    let target = ctx.look(&whole).await?;
    let folder = target.as_ref().filter(|t| t.is_folder()).map(|t| t.path.clone());
    // Also if some of them aren't there: the one that is left isn't meant to become the target.
    if folder.is_none() && (from.len() > 1 || args.words.len() > 1 || to.text.ends_with('/')) {
        return Err(says(&whole, if target.is_some() { &Fault::NotAFolder } else { &Fault::NotFound }));
    }
    let mut done = Done { all: sure, over, answers, ..Done::default() };
    if !put(ctx, moves, from, folder, whole, &mut done).await? {
        return Ok(none());
    }
    Ok(if moves || ctx.sure { none() } else { say(text::count(done.files, "file")) })
}

/// Copies or moves all of them into the folder, or the only one to the path `whole`. False: nothing could be.
pub(crate) async fn put(ctx: &Ctx, moves: bool, from: Vec<Found>, folder: Option<String>, whole: String, done: &mut Done) -> Res<bool> {
    let (several, all) = (from.len() > 1, from.len());
    let mut wrong = 0;
    let place_of_it = folder.clone().unwrap_or(whole.clone());
    for f in from {
        let mut to = folder.as_ref().map_or(whole.clone(), |t| path::join(t, path::name(&f.path)));
        let same = path::same(&f.path, &to);
        // Another way to write its own name.
        if moves && !several && path::same(&f.path, &whole) && f.path != whole {
            to = whole.clone();
        } else if same || f.is_folder() && path::inside(&to, &f.path).is_some() {
            ctx.fault(format!("{}: {}", path::shown(&f.path), if same { "is the same file" } else { "can't go into itself" }));
            wrong += 1;
            continue;
        }
        let result = if moves { move_one(ctx, &f, &to, same, several, done).await } else { copy_tree(ctx, &f, &to, several, done).await.map(|_| ()) };
        if let Err(why) = result {
            if done.fresh.is_some() && why != ENDED {
                ctx.fault(why);
                continue;
            }
            if done.files > 0 {
                ctx.out(Out::Lines(vec![text::line(Ink::Normal, format!("{} done, then:", text::count(done.files, "file")))]));
            }
            return Err(why);
        }
    }
    if wrong == all {
        return Ok(false);
    }
    // Whoever reads that it is done may pull the stick out.
    settled(ctx, &place_of_it, done).await?;
    Ok(true)
}

/// Waits until the disk has all of it. False: it doesn't, and somebody goes on without.
async fn settled(ctx: &Ctx, path: &str, done: &mut Done) -> Res<bool> {
    while let Err(why) = ctx.settle(path).await {
        if !again(ctx, done, why).await? {
            return Ok(false);
        }
    }
    if let Some(fresh) = &mut done.fresh {
        *fresh = Fresh::default();
    }
    Ok(true)
}

/// Something didn't work. True: it is to be tried once more, and all that may be lost was done again; false: without it.
async fn again(ctx: &Ctx, done: &mut Done, mut why: String) -> Res<bool> {
    if done.fresh.is_none() {
        return Err(why);
    }
    loop {
        match ctx.ask(why, TRY).await {
            0 => (),
            1 => return Ok(false),
            _ => return Err(ENDED.into()),
        }
        match redo(ctx, done).await {
            Ok(()) => return Ok(true),
            Err(new) => why = new,
        }
    }
}

async fn redo(ctx: &Ctx, done: &mut Done) -> Res<()> {
    let all = done.fresh.as_ref().map(|f| f.all.clone()).unwrap_or_default();
    let (files, bytes) = (done.files, done.bytes);
    for (from, to) in all {
        let there = ctx.look(&to).await?;
        if from.is_none() && there.is_none() {
            // Only what was made here: the disk itself has to be there.
            ctx.make_folder(&to).await.map_err(|f| says(&to, &f))?;
        }
        if let Some(from) = from {
            let over = there.is_some();
            let result = copy_file(ctx, &from, &to, over, done).await;
            (done.files, done.bytes) = (files, bytes);
            result?;
        }
    }
    Ok(())
}

/// What may be done with a path that something is to go to.
pub(crate) enum May {
    Keep,
    Make,
    Replace(Found),
}

/// Files that are there are only replaced if a person says so.
pub(crate) async fn may_replace(ctx: &Ctx, to: &str, several: bool, done: &mut Done) -> Res<May> {
    let Some(old) = ctx.look(to).await? else { return Ok(May::Make) };
    if old.is_folder() {
        return Err(says(&old.path, &Fault::Exists));
    }
    // Without a clock nothing is known to be older.
    if done.over == Over::Keeps || done.over == Over::Newer && done.time != 0 && old.entry.time >= done.time {
        return Ok(May::Keep);
    }
    if !done.all && old.entry.kind != Kind::Value {
        let buttons: &[&str] = match several {
            true if done.fresh.is_some() => &["Replace", "Keep", "All", "None", "Newer"],
            true => &["Replace", "Keep", "All"],
            false => &["Replace", "Keep"],
        };
        match answer(ctx, &mut done.answers, format!("{} is there already. Replace it?", path::shown(&old.path)), buttons).await? {
            0 => (),
            1 => return Ok(May::Keep),
            2 => done.all = true,
            3 => {
                done.over = Over::Keeps;
                return Ok(May::Keep);
            }
            _ => {
                (done.over, done.all) = (Over::Newer, true);
                if done.time != 0 && old.entry.time >= done.time {
                    return Ok(May::Keep);
                }
            }
        }
    }
    Ok(May::Replace(old))
}

async fn move_one(ctx: &Ctx, from: &Found, to: &str, same: bool, several: bool, done: &mut Done) -> Res<()> {
    if place(ctx, &from.path).await != place(ctx, to).await {
        // What a machine makes of a file may be something else.
        done.check = machine(ctx, &from.path).await.is_none() && machine(ctx, to).await.is_none();
        let kept = copy_tree(ctx, from, to, several, done).await?;
        // Nothing goes away that wasn't copied, and is there to stay.
        if kept == 0 && settled(ctx, to, done).await? {
            ctx.gives(&from.path, to)?;
            remove_tree(ctx, from).await?;
        }
        return Ok(());
    }
    if !same {
        done.time = from.entry.time;
        match may_replace(ctx, to, several, done).await? {
            May::Keep => return Ok(()),
            May::Make => (),
            May::Replace(old) if !from.is_folder() && machine(ctx, to).await.is_none() => {
                ctx.replace(&from.path, &old.path).await?;
                done.files += 1;
                return Ok(());
            }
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
    let mut walk = Walk::<(String, String)>::new();
    let mut next = Some((from.clone(), String::from(to)));
    loop {
        let (f, to) = match next.take() {
            Some(first) => first,
            None => match walk.next() {
                Some(Way::To((from, to), e)) => {
                    let to = path::join(to, &e.name);
                    (Found::new(path::join(from, &e.name), e), to)
                }
                Some(Way::Out(_)) => continue,
                None => return Ok(kept),
            },
        };
        let copied = loop {
            match copy_one(ctx, &f, &to, several, done).await {
                Ok(copied) => break copied,
                Err(why) => {
                    if !again(ctx, done, why).await? {
                        break Copied::Not;
                    }
                }
            }
        };
        if done.fresh.as_ref().is_some_and(Fresh::is_much) {
            settled(ctx, &to, done).await?;
        }
        match copied {
            Copied::Not => kept += 1,
            Copied::File => (),
            Copied::Folder(inside) => walk.enter((f.path, to), inside).map_err(|why| format!("cp: {why}"))?,
        }
    }
}

enum Copied {
    Not,
    File,
    /// It is there, and this has to go into it.
    Folder(Vec<Entry>),
}

async fn copy_one(ctx: &Ctx, f: &Found, to: &str, several: bool, done: &mut Done) -> Res<Copied> {
    if f.is_folder() {
        match ctx.look(to).await? {
            Some(t) if !t.is_folder() => return Err(says(to, &Fault::NotAFolder)),
            Some(_) => (),
            None => {
                ctx.make_folder(to).await.map_err(|e| says(to, &e))?;
                if let Some(fresh) = &mut done.fresh {
                    fresh.all.push((None, to.into()));
                }
            }
        }
        return ctx.list(&f.path).await.map(Copied::Folder);
    }
    done.time = f.entry.time;
    {
        let progress = &mut ctx.port.borrow_mut().progress;
        (progress.name, progress.at, progress.size, progress.files) = (f.entry.name.clone(), 0, f.entry.size, done.files);
    }
    let begun = done.fresh.as_ref().is_some_and(|n| n.begun.as_deref() == Some(to));
    let may = match begun {
        // Nobody else made it.
        true => ctx.look(to).await?.map_or(May::Make, May::Replace),
        false => may_replace(ctx, to, several, done).await?,
    };
    let to: String = match may {
        May::Keep => return Ok(Copied::Not),
        May::Replace(old) if old.entry.kind == Kind::Value => return copy_value(ctx, &f.path, &old.path, done).await.map(|()| Copied::File),
        May::Make => {
            if let Some(fresh) = &mut done.fresh {
                fresh.begun = Some(to.into());
            }
            copy_file(ctx, &f.path, to, false, done).await?;
            to.into()
        }
        May::Replace(old) => {
            copy_file(ctx, &f.path, &old.path, true, done).await?;
            old.path
        }
    };
    if let Some(fresh) = &mut done.fresh {
        fresh.begun = None;
        fresh.all.push((Some(f.path.clone()), to));
        fresh.bytes += f.entry.size;
    }
    Ok(Copied::File)
}

async fn copy_value(ctx: &Ctx, from: &str, to: &str, done: &mut Done) -> Res<()> {
    let data = ctx.read(from, 0, PIECE).await?;
    ctx.write(to, 0, data).await?;
    done.files += 1;
    Ok(())
}

/// `over`: a file that is there makes way.
pub(crate) async fn copy_file(ctx: &Ctx, from: &str, to: &str, over: bool, done: &mut Done) -> Res<()> {
    let ctx = &Ctx { copies: Some(alloc::rc::Rc::new((from.into(), to.into()))), ..ctx.clone() };
    let mut writer = Writer::on(ctx, to, over).await;
    let result = copy_pieces(ctx, from, to, &mut writer, done).await;
    if result.is_err() {
        writer.give_up().await;
    }
    result
}

/// From this size on a file is too long for FAT32.
const LONG_FILE: u64 = 1 << 32;
/// So much of a file is copied before anybody asks how long it is: most are shorter.
const SHORT_FILE: u64 = 64 << 20;

/// Where files of any size can be: a USB disk with exFAT, also as the home, and the network. Not the card.
async fn takes_long(ctx: &Ctx, to: &str) -> bool {
    let to = to.trim_start_matches('/');
    let mut parts = to.split('/');
    let name = match parts.next().unwrap_or("").to_ascii_lowercase().as_str() {
        "net" => return true,
        "usb" => parts.next().map(String::from),
        _ => match ctx.now(|w| w.home()).await {
            Where::Disk(name) if crate::home::moves(to) => Some(name),
            _ => None,
        },
    };
    let volumes = ctx.now(|w| w.volumes()).await;
    name.is_some_and(|n| volumes.iter().any(|v| v.name.eq_ignore_ascii_case(&n) && v.kind == "exFAT"))
}

async fn copy_pieces(ctx: &Ctx, from: &str, to: &str, writer: &mut Writer, done: &mut Done) -> Res<()> {
    let mut at = 0;
    let mut asked = false;
    loop {
        let data = ctx.read(from, at, piece(to)).await?;
        let len = data.len() as u64;
        if len == 0 {
            break;
        }
        writer.write(data).await.map_err(|f| says(to, &f))?;
        at += len;
        done.bytes += len;
        {
            let progress = &mut ctx.port.borrow_mut().progress;
            (progress.at, progress.files, progress.bytes) = (at, done.files, done.bytes);
        }
        // Else it would be told after 4 GB.
        if at >= SHORT_FILE && !core::mem::replace(&mut asked, true) && ctx.look(from).await?.is_some_and(|f| f.entry.size >= LONG_FILE) && !takes_long(ctx, to).await {
            return Err(format!("{} has 4 GB or more, and FAT32 has no room for such a file: only a disk with exFAT takes it", path::shown(from)));
        }
        if done.bytes >= done.told + TELL {
            done.told = done.bytes;
            ctx.status(format!("{}  {}", text::count(done.files, "file"), text::size(done.bytes)));
        }
    }
    if done.check && at > 0 {
        check(ctx, from, writer.path(), to).await?;
    }
    writer.finish().await.map_err(|f| says(to, &f))?;
    done.files += 1;
    Ok(())
}

/// Whether both are the same. `to`: what it will be called.
pub(crate) async fn check(ctx: &Ctx, from: &str, copy: &str, to: &str) -> Res<()> {
    // Else it may come from memory.
    ctx.settle(copy).await?;
    let (mut at, len) = (0, LARGE);
    loop {
        let (a, b) = (ctx.read(from, at, len).await?, ctx.read(copy, at, len).await?);
        if a != b {
            return Err(format!("{}: the copy isn't the same, nothing was moved", path::shown(to)));
        }
        if a.is_empty() {
            return Ok(());
        }
        at += a.len() as u64;
        ctx.status(format!("checked  {}", text::size(at)));
    }
}

/// Of the image of a hard disk: what an old file system needs, and what can be counted with 32 bits.
const HARD: core::ops::RangeInclusive<u64> = 256 << 10..=2000 << 20;

/// `20M`, `512k`, or bytes: in whole sectors.
fn disk_size(text: &str) -> Option<u64> {
    let (digits, unit) = match text.char_indices().last()? {
        (i, 'k' | 'K') => (&text[..i], 1 << 10),
        (i, 'm' | 'M') => (&text[..i], 1 << 20),
        (i, 'g' | 'G') => (&text[..i], 1 << 30),
        _ => (text, 1),
    };
    text::number(digits)?.checked_mul(unit).map(|n| n / 512 * 512).filter(|n| HARD.contains(n))
}

async fn unzip(ctx: &Ctx, mut args: Args) -> Res<Input> {
    if args.words.is_empty() {
        return Err(format!("unzip: which file? {}", args.usage()));
    }
    let names = args.words.split_off(1).into_iter().map(|w| w.text).collect();
    let files = files(ctx, &args.words).await?;
    let [file] = &files[..] else { return Err("unzip: one .zip at a time".into()) };
    if file.is_folder() {
        return Err(says(&file.path, &Fault::IsAFolder));
    }
    if args.has('l') {
        return crate::unzip::list(ctx, file, names).await;
    }
    let to = ctx.whole(args.value('d').unwrap_or_default());
    crate::unzip::unzip(ctx, file, Unzip { names, to, sure: args.has('f') || args.has('o'), part: None }).await
}

async fn gzip(ctx: &Ctx, args: Args, input: Option<Input>) -> Res<Input> {
    let does = match args.command {
        _ if args.has('t') => Does::Test,
        "gzip" if !args.has('d') => Does::Pack,
        _ => Does::Unpack,
    };
    let how = GzipHow { does, out: args.has('c') || args.command == "zcat", keep: args.has('k'), sure: args.has('f') };
    if args.words.iter().all(|w| w.text == "-" && !w.quoted) {
        let input = input.ok_or_else(|| format!("{}: which file? {}", args.command, args.usage()))?;
        return pack::gzip(ctx, Vec::new(), Some(input), how).await;
    }
    pack::gzip(ctx, files(ctx, &args.words).await?, None, how).await
}

async fn tar(ctx: &Ctx, args: Args, input: Option<Input>) -> Res<Input> {
    let does: Vec<char> = "cxt".chars().filter(|c| args.has(*c)).collect();
    let [does] = does[..] else { return Err(format!("tar: one of -c, -x and -t. {}", args.usage())) };
    // Where names begin. The .tar itself is named from where one is.
    let base = ctx.find(&ctx.whole(args.value('C').unwrap_or_default())).await?;
    if !base.is_folder() {
        return Err(says(&base.path, &Fault::NotAFolder));
    }
    let file = args.value('f').filter(|f| *f != "-").map(|f| ctx.whole(f));
    if does == 'c' {
        if args.words.is_empty() {
            return Err(format!("tar: which files? {}", args.usage()));
        }
        let there = Ctx { folder: base.path.clone(), ..ctx.clone() };
        let files = files(&there, &args.words).await?;
        let packed = args.has('z') || file.as_ref().is_some_and(|f| path::fits("*.gz", f) || path::fits("*.tgz", f));
        return pack::make(ctx, Make { files, base: base.path, to: file, zip: false, packed, tells: args.has('v'), sure: args.has('U') }).await;
    }
    let (input, from) = match file {
        Some(file) => {
            let file = ctx.find(&file).await?;
            (Files::large(ctx, &file)?, Some(file.path))
        }
        None => (input.ok_or_else(|| format!("tar: which file? {}", args.usage()))?, None),
    };
    let names = args.words.iter().map(|w| w.text.clone()).collect();
    pack::take(ctx, input, Take { names, to: base.path, from, lists: does == 't', out: args.has('O'), keep: args.has('k'), tells: args.has('v'), sure: args.has('U'), part: None, looks: None }).await
}

async fn zip(ctx: &Ctx, mut args: Args) -> Res<Input> {
    if args.words.len() < 2 {
        return Err(format!("zip: which .zip, and what into it? {}", args.usage()));
    }
    let name = args.words.remove(0);
    let to = (name.text != "-").then(|| ctx.whole(&if path::name(&name.text).contains('.') { name.text } else { name.text + ".zip" }));
    let files = files(ctx, &args.words).await?;
    pack::make(ctx, Make { files, base: ctx.folder.clone(), to, zip: true, packed: false, tells: args.has('v'), sure: args.has('f') }).await
}

pub(crate) async fn hard_disk(ctx: &Ctx, args: Args) -> Res<Input> {
    let size = match args.value('s') {
        Some(word) => Some(disk_size(word).ok_or_else(|| format!("hdimage: how large, as 100M? {}", args.usage()))?),
        None => None,
    };
    let Some(from) = args.words.first() else { return Err(format!("hdimage: which folder or .zip? {}", args.usage())) };
    let from = ctx.find(&ctx.whole(&from.text)).await?;
    let to = args.words.get(1).map(|w| ctx.whole(&w.text));
    if to.as_ref().is_some_and(|to| !path::fits("*.img", to)) {
        return Err("hdimage: the name of the disk has to end in .img".into());
    }
    let wanted = HardDisk { to, size, dos: args.value('d').map(|p| ctx.whole(p)), run: args.value('r').map(String::from), sure: args.has('f') };
    crate::hdimage::hdimage(ctx, &from, wanted).await
}

async fn make_disk(ctx: &Ctx, args: Args) -> Res<Input> {
    let sure = args.has('f') || ctx.sure;
    args.at_most(1)?;
    let Some(file) = args.words.first() else { return Err(format!("mkdisk: which name? {}", args.usage())) };
    let (to, name, size) = (ctx.whole(&file.text), args.value('n').map(String::from), args.value('s'));
    // A hard disk: what `part` does with it then.
    let mut formats: Option<table::Flags> = None;
    // The whole of it, or only its size: then it is full of zeros.
    let (size, mut data) = if [".hdf", ".img"].iter().any(|e| to.to_lowercase().ends_with(e)) {
        if name.is_none() && args.has('t') {
            return Err(format!("mkdisk: which name, as it gets a file system? {}", args.usage()));
        }
        formats = name.map(|name| {
            let form = args.value('t').map(|t| ('t', String::from(t)));
            form.into_iter().chain([('n', name)]).collect()
        });
        let size = size.and_then(disk_size).ok_or_else(|| format!("mkdisk: how large, -s 256k to 2000M? {}", args.usage()))?;
        (size, Vec::new())
    } else {
        if size.is_some() || args.has('t') {
            return Err(format!("mkdisk: {} has one {} only", path::name(&to), if size.is_some() { "size" } else { "file system" }));
        }
        let p = to.clone();
        let data = ctx.now(move |w| w.blank_disk(&p, name.as_deref())).await.ok_or_else(|| format!("mkdisk: d64, adf, hdf or img? {}", args.usage()))?;
        (data.len() as u64, data)
    };
    let (to, over) = match may_replace(ctx, &to, false, &mut Done { all: sure, ..Done::default() }).await? {
        May::Keep => return Ok(none()),
        May::Make => (to, false),
        May::Replace(old) => (old.path, true),
    };
    let p = to.clone();
    let free = ctx.world(move |w| w.room(path::parent(&p))).await.map_err(|f| says(&to, &f))?.free;
    if free < size {
        return Err(format!("{}: needs {}, there is room for {}", path::shown(&to), text::size(size), text::size(free)));
    }
    let mut writer = Writer::on(ctx, &to, over).await;
    let result = async {
        let mut left = size;
        while left > 0 {
            let len = left.min(PIECE as u64) as usize;
            let piece = if data.is_empty() { vec![0; len] } else { data.drain(..len).collect() };
            writer.write(piece).await?;
            left -= len as u64;
            if left.is_multiple_of(TELL) {
                ctx.status(format!("{} of {}", text::size(size - left), text::size(size)));
            }
        }
        writer.finish().await
    }
    .await;
    if result.is_err() {
        writer.give_up().await;
    }
    result.map_err(|f| says(&to, &f))?;
    if let Some(flags) = formats {
        let words = ["format", &to].map(|w| Word { text: w.into(), quoted: true });
        let said = Box::pin(crate::errand::here::run_on(ctx, "part", flags, words.into(), None, Some(to.clone()))).await;
        if said.is_err() {
            _ = ctx.world(move |w| w.remove(&to)).await;
        }
        return said;
    }
    Ok(if ctx.sure { none() } else { say(format!("{}, {}", path::name(&to), text::size(size))) })
}

async fn rm(ctx: &Ctx, args: Args, input: Option<Input>) -> Res<Input> {
    let how = args.flags.iter().rfind(|f| matches!(f.0, 'f' | 'i')).map(|f| f.0);
    let (deep, forced, asks) = (args.has('r') || args.has('R'), how == Some('f'), how == Some('i'));
    let mut input = input;
    let mut answers = input.take_if(|_| asks && !args.words.is_empty()).map(Answers::on);
    let mut words = args.words.clone();
    if forced {
        // What isn't there needs no removing.
        words.clear();
        for w in &args.words {
            match one(ctx, w).await {
                Err(_) if w.text.is_empty() || path::is_pattern(&w.text) || ctx.look(&ctx.whole(&w.text)).await?.is_none() => (),
                _ => words.push(w.clone()),
            }
        }
    }
    let mut all = files(ctx, &words).await?;
    all.extend(piped("rm", input).await?);
    if all.is_empty() {
        return if forced { Ok(none()) } else { Err(format!("rm: what? {}", args.usage())) };
    }
    if let Some(f) = all.iter().find(|f| f.path == "/") {
        return Err(says(&f.path, &Fault::ReadOnly));
    }
    all.retain(|f| {
        let stays = f.is_folder() && !deep;
        if stays {
            ctx.fault(format!("{}: is a folder. rm -r removes it and all in it", path::shown(&f.path)));
        }
        !stays
    });
    let Some(first) = all.first() else { return Ok(none()) };
    if !forced && !asks && !ctx.sure {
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
        if asks {
            let question = if f.is_folder() { format!("Remove the folder {} and all in it?", f.entry.name) } else { format!("Remove {}?", f.entry.name) };
            if answer(ctx, &mut answers, question, ERASE).await? != 0 {
                continue;
            }
        }
        n += remove_tree(ctx, f).await?;
        if f.is_folder() && path::inside(&ctx.folder, &f.path).is_some() {
            *ctx.moved.borrow_mut() = Some(path::parent(&f.path).into());
        }
    }
    Ok(if ctx.sure { none() } else { say(format!("{n} removed")) })
}

/// A sentence for a person, numbers for all others, each with the name of its file.
async fn wc(ctx: &Ctx, args: Args, input: Option<Input>, last: bool) -> Res<Input> {
    let only = args.letters();
    let files = starts_of(ctx, &args.words).await?;
    // As wide as the largest of all can be. What comes through a pipe can't be known before.
    let bytes: u64 = files.iter().map(|f| f.entry.size).sum();
    let lone = args.words.len() < 2 && files.len() < 2 && only.chars().filter(|c| "lwmc".contains(*c)).count() == 1;
    let width = if lone { 1 } else if files.is_empty() { 7 } else { format!("{bytes}").len() };
    let row = |c: &streams::Count, name: &str| {
        let numbers: Vec<String> = c.numbers(&only).iter().map(|n| format!("{n:width$}")).collect();
        let numbers = numbers.join(" ");
        let name = fit::middle(name, ctx.width().map_or(usize::MAX, |room| room.saturating_sub(numbers.len() + 1).max(8)));
        format!("{numbers}{}{name}", if name.is_empty() { "" } else { " " })
    };
    let said = only.is_empty() && last && ctx.screen;
    if files.is_empty() {
        let count = streams::count(source(ctx, &args, files, input)?).await?;
        return Ok(say(if said { count.words() } else { row(&count, "") }));
    }
    let (mut all, mut sum) = (Vec::new(), streams::Count::default());
    let several = files.len() > 1 || args.words.len() > 1;
    for f in files {
        let name = f.entry.name.clone();
        let count = match Files::of(ctx, vec![f]) {
            Ok(input) => streams::count(input).await?,
            Err(why) => {
                ctx.fault(why);
                continue;
            }
        };
        sum.add(&count);
        all.push(if said && !several { count.words() } else { row(&count, &name) });
    }
    if several {
        all.push(row(&sum, "total"));
    }
    Ok(say_all(all))
}

/// How many files and folders it were.
pub(crate) async fn remove_tree(ctx: &Ctx, f: &Found) -> Res<usize> {
    let mut walk = Walk::<String>::new();
    let mut next = Some((f.path.clone(), f.is_folder()));
    let mut n = 0usize;
    loop {
        let (path, full) = match next.take() {
            Some(first) => first,
            None => match walk.next() {
                Some(Way::To(folder, e)) => (path::join(folder, &e.name), e.kind == Kind::Folder),
                // It is empty now.
                Some(Way::Out(folder)) => (folder, false),
                None => return Ok(n),
            },
        };
        if full {
            let inside = ctx.list(&path).await?;
            walk.enter(path, inside).map_err(|why| format!("rm: {why}"))?;
            continue;
        }
        ctx.remove(&path).await?;
        n += 1;
        ctx.port.borrow_mut().progress.files += 1;
        if n.is_multiple_of(20) {
            ctx.status(format!("{n} removed"));
        }
    }
}

/// Games and states in these folders whose names begin like this; with `deep` in their folders, too, whether they are there or not.
/// A whole name counts alone.
async fn beginning(ctx: &Ctx, mut folders: Vec<String>, start: &str, deep: bool) -> Res<Vec<Found>> {
    let mut games = Vec::new();
    let mut looked = 0;
    while let Some(folder) = folders.pop().filter(|_| looked < 1000) {
        looked += 1;
        let entries = match ctx.list(&folder).await {
            Err(_) if deep => continue,
            entries => entries?,
        };
        for e in entries {
            match e.kind {
                Kind::Folder if deep && folders.len() < 1000 => folders.push(path::join(&folder, &e.name)),
                Kind::Game | Kind::State if games.len() < MOST_FILES && path::behind(&e.name, start).is_some() => games.push(Found::new(path::join(&folder, &e.name), e)),
                _ => {}
            }
        }
    }
    let mut games = first_disks(games).await;
    if games.len() > 1 && let Some(i) = games.iter().position(|f| is_called(f, start)) {
        games = Vec::from([games.swap_remove(i)]);
    }
    Ok(games)
}

/// Of one that begins like this: whether nothing else comes behind it.
fn is_called(f: &Found, start: &str) -> bool {
    let whole = |name: &str| name.chars().count() == start.chars().count();
    whole(f.entry.name.rsplit_once('.').map_or(f.entry.name.as_str(), |(stem, _)| stem)) || disk(f).is_some_and(|d| whole(d.title()))
}

/// Whether a game or an app begins like this, so that `run` would take it: here first, then elsewhere. `whole`: only one with this very name.
pub(crate) async fn is_begun(ctx: &Ctx, start: &str, whole: bool) -> bool {
    let has = |games: Res<Vec<Found>>| games.is_ok_and(|g| g.iter().any(|f| !whole || is_called(f, start)));
    let here = [APPS].iter().chain(&GAMES).map(|f| String::from(*f)).collect();
    if has(beginning(ctx, here, start, true).await) {
        return true;
    }
    let on = |other: &String| GAMES.map(|folder| format!("{other}{folder}"));
    has(beginning(ctx, others(ctx).await.iter().flat_map(on).collect(), start, true).await)
}

/// `None`: it isn't one of several disks.
fn disk(f: &Found) -> Option<OneOf> {
    let name = &f.entry.name;
    // Those of a .zip are the same for all systems.
    let system = || System::of_path(&f.path).or_else(|| is_zip(name).then_some(System::ALL[0]));
    if f.entry.kind == Kind::Game { OneOf::new(system()?, name) } else { None }
}

/// The disks of a game are one, as in the list of games: the first of those that are there.
async fn first_disks(all: Vec<Found>) -> Vec<Found> {
    let mut games: Vec<(u16, Found)> = Vec::new();
    let mut known = BTreeMap::new();
    for (i, f) in all.into_iter().enumerate() {
        if i % 64 == 63 {
            pause().await;
        }
        let Some(one) = disk(&f) else {
            games.push((0, f));
            continue;
        };
        let ending = f.entry.name.rsplit_once('.').map_or("", |(_, ending)| ending);
        let key = format!("{}/{}/{ending}", path::parent(&f.path), one.title()).to_ascii_lowercase();
        let place = *known.entry(key).or_insert(games.len());
        match games.get_mut(place) {
            Some(other) if one.number < other.0 => *other = (one.number, f),
            Some(_) => {}
            None => games.push((one.number, f)),
        }
    }
    games.into_iter().map(|(_, f)| f).collect()
}

/// What `run` means by a name.
pub(crate) async fn runs(ctx: &Ctx, name: &str) -> Res<Found> {
    let is_game = |k: Kind| matches!(k, Kind::Game | Kind::State);
    let whole = ctx.whole(name);
    Ok(match ctx.look(&whole).await? {
        // The folder of a machine may have the name of its app.
        Some(f) if is_game(f.entry.kind) || name.contains('/') => f,
        other => {
            // The start of a name is enough if only one has it: here, or else an app or anywhere below the games, songs and pictures, on the card before the sticks and shares.
            let start = path::name(&whole);
            let mut games = beginning(ctx, vec![path::parent(&whole).into()], start, false).await?;
            if games.is_empty() && !name.contains('/') {
                games = beginning(ctx, vec![APPS.into()], start, false).await.unwrap_or_default();
                if !games.iter().any(|g| path::same(&g.entry.name, start)) {
                    games.extend(beginning(ctx, GAMES.map(String::from).into(), start, true).await?);
                    if games.is_empty() {
                        let on = |other: &String| GAMES.map(|folder| format!("{other}{folder}"));
                        games = beginning(ctx, others(ctx).await.iter().flat_map(on).collect(), start, true).await?;
                    }
                } else {
                    games.retain(|g| path::same(&g.entry.name, start));
                }
            }
            match games.len() {
                0 if other.is_none() && !name.contains('/') => return Err(format!("run: no game, app, song or picture begins with {name}")),
                0 => other.ok_or_else(|| says(&whole, &Fault::NotFound))?,
                1 => games.remove(0),
                n => return Err(format!("{name}: {n} names start like this")),
            }
        }
    })
}

/// What could be meant by a name that nothing has: whole paths, the best first.
pub(crate) async fn nearest(ctx: &Ctx, name: &str) -> Vec<String> {
    const MOST: usize = 5;
    let words: Vec<String> = name.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 1).map(String::from).collect();
    let mut best: Vec<(usize, String)> = Vec::new();
    let mut folders: Vec<String> = GAMES.iter().chain(&[APPS, path::HOME]).map(|f| String::from(*f)).collect();
    let (mut looked, mut far) = (0, others(ctx).await);
    while looked < 1000 && let Some(folder) = folders.pop() {
        looked += 1;
        for e in ctx.list(&folder).await.unwrap_or_default() {
            let low = e.name.to_lowercase();
            // Whole words count for more than letters somewhere, and short names for more than long ones.
            let n = words.iter().filter(|w| low.contains(w.as_str())).count();
            if n > 0 && !path::is_hidden(&e.name) {
                let score = n * 1000 + 200 * usize::from(words.iter().any(|w| low.starts_with(w.as_str()))) + 200usize.saturating_sub(low.len());
                best.push((score, path::join(&folder, &e.name)));
                best.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
                best.truncate(MOST);
            }
            if e.kind == Kind::Folder && folders.len() < 1000 {
                folders.push(path::join(&folder, &e.name));
            }
        }
        // What is here comes first: a share may take its time.
        if folders.is_empty() && best.is_empty() {
            folders.extend(far.drain(..).flat_map(|other| GAMES.map(|f| format!("{other}{f}"))));
        }
    }
    best.into_iter().map(|b| b.1).collect()
}

async fn start(ctx: &Ctx, args: Args, input: Option<Input>) -> Res<Input> {
    // A box for the same reason as below.
    if args.words.len() > 1
        && let Some(done) = Box::pin(crate::links::run(ctx, &args)).await?
    {
        return Ok(done);
    }
    let is_game = |k: Kind| matches!(k, Kind::Game | Kind::State);
    let found = match args.name() {
        None => piped("run", input).await?.into_iter().find(|f| is_game(f.entry.kind)).ok_or_else(|| format!("run: what? {}", args.usage()))?,
        Some(name) => runs(ctx, &name).await?,
    };
    if crate::story::is_one(&found) {
        // Not in this one: a command within a command would take its room on the stack as well.
        alloc::boxed::Box::pin(crate::errand::here::story(ctx, &found)).await?;
        return Ok(none());
    }
    // The file of an app: the system knows whether it is one that it can start.
    let is_app = found.entry.kind == Kind::File && found.path.to_ascii_lowercase().ends_with(".app");
    if !is_game(found.entry.kind) && !is_app {
        return Err(format!("{}: isn't a game, a song, a picture or a state", path::shown(&found.path)));
    }
    launch(ctx, found, None).await
}

/// Those that aren't in the kernel. In a box, that is made in here: a script that calls itself would have all of it on the stack each time.
#[inline(never)]
fn outside(ctx: &Ctx, args: Args, input: Option<Input>) -> Pin<Box<dyn Future<Output = Res<Input>> + '_>> {
    Box::pin(crate::errand::here::run(ctx, args.command, args.flags, args.words, input))
}

/// A cartridge for the Neo Geo is only known by its folder. Anywhere else its .zip would be one with nothing in it. In a box, as `outside`.
#[inline(never)]
fn astray<'a>(ctx: &'a Ctx, found: &'a Found) -> Pin<Box<dyn Future<Output = Option<String>> + 'a>> {
    Box::pin(async move {
        let all = crate::unzip::look(ctx, found).await.ok()?;
        let path = path::shown(&found.path);
        flyback_games::is_cartridge(all.iter().map(|e| e.name.as_str()))
            .then(|| format!("{path} is a game for the Neo Geo and belongs into its folder: mv {} /games/neogeo", crate::parse::quote(&path, false)))
    })
}

/// A game or a state, in front of everything, or an app with words behind its name.
pub(crate) async fn launch(ctx: &Ctx, found: Found, words: Option<String>) -> Res<Input> {
    let is_astray = flyback_systems::is_zip(&found.path) && !found.path.to_ascii_lowercase().contains("/games/neogeo/");
    if is_astray && let Some(why) = astray(ctx, &found).await {
        return Err(why);
    }
    let p = found.path.clone();
    ctx.port.borrow_mut().leaving = true;
    let started = ctx.world(move |w| match &words {
        Some(words) => w.start_with(&p, words),
        None => w.start(&p),
    }).await;
    if started.is_err() {
        ctx.port.borrow_mut().leaving = false;
    }
    started.map_err(|f| says(&found.path, &f))?;
    let (id, title) = ctx.now(|w| w.guest()).await.map_or((None, found.entry.name), |g| (Some(g.id), g.title));
    ctx.out(Out::Started { id, title, path: Some(found.path) });
    Ok(none())
}

/// The open game that is meant: by its folder, its number, its whole name, or the start of it if that is enough.
pub async fn opened(ctx: &Ctx, command: &str, typed: &str) -> Res<Open> {
    let mut open = ctx.now(|w| w.opened()).await;
    let whole = ctx.whole(typed);
    // The folder first: two may have the same title.
    let folder = |o: &Open| path::same(&o.folder, &whole) || path::same(path::name(&o.folder), typed);
    let title = |o: &Open| path::same(&o.title, typed);
    let number = |o: &Open| typed.parse() == Ok(o.id);
    if let Some(i) = open.iter().position(folder).or_else(|| open.iter().position(title)).or_else(|| open.iter().position(number)) {
        return Ok(open.swap_remove(i));
    }
    open.retain(|o| path::behind(path::name(&o.folder), typed).is_some());
    match open.len() {
        0 => Err(format!("{command}: {typed} isn't open")),
        1 => Ok(open.remove(0)),
        n => Err(format!("{typed}: {n} open ones start like this")),
    }
}

/// What is open: a game or an app, or a program of the shell that stands still.
pub enum Meant {
    Game(Open),
    Program(Standing),
}

/// The one that is meant, as with `opened`.
pub async fn meant(ctx: &Ctx, command: &str, typed: &str) -> Res<Meant> {
    let find = |whole| ctx.port.borrow().rack.borrow().find(typed, whole).cloned();
    if let Some(one) = find(true) {
        return Ok(Meant::Program(one));
    }
    match opened(ctx, command, typed).await {
        Ok(open) => Ok(Meant::Game(open)),
        Err(why) => find(false).map(Meant::Program).ok_or(why),
    }
}

/// It comes when this line is over.
fn bring(ctx: &Ctx, number: u32) -> Input {
    ctx.port.borrow().rack.borrow_mut().bring = Some(number);
    none()
}

/// `save` and `load`: the places for states of an open game.
async fn places(ctx: &Ctx, mut args: Args) -> Res<Input> {
    const PLACES: u8 = 8;
    let command = args.command;
    let loads = command == "load";
    let place = match args.words.first().map(|w| w.text.to_lowercase()) {
        Some(p) if loads && (p == "last" || p == "before") => Some(p),
        Some(p) => match p.parse::<u8>() {
            Ok(n) if (1..=PLACES).contains(&n) => Some(format!("{n}")),
            Ok(_) => return Err(format!("{command}: a place from 1 to {PLACES}")),
            // Only the name of a game: what there is of it.
            Err(_) => None,
        },
        None => None,
    };
    if place.is_some() {
        args.words.remove(0);
    }
    let game = match args.name() {
        Some(name) => opened(ctx, command, &name).await?,
        None => ctx.now(|w| w.opened()).await.into_iter().next().ok_or_else(|| format!("{command}: nothing is open. run starts a game"))?,
    };
    let (title, folder) = (game.title, path::join(&game.folder, "states"));
    let Some(place) = place else {
        let all = ctx.list(&folder).await?;
        if all.is_empty() {
            return Ok(say(format!("{title} has no states yet. save 1 keeps one")));
        }
        let mut listed = Listed::default();
        listed.add(&folder, all).map_err(|why| format!("{command}: {why}"))?;
        return Ok(listed.on());
    };
    if loads {
        let state = ctx.look(&path::join(&folder, &place)).await?;
        let state = state.ok_or_else(|| if place.len() == 1 { format!("load: place {place} of {title} is empty") } else { format!("load: {title} has no such state yet") })?;
        return launch(ctx, state, None).await;
    }
    let (id, n) = (game.id, place.parse().unwrap_or(1));
    if let Err(why) = ctx.world(move |w| w.save(id, n)).await {
        let why = match (why, ctx.now(|w| w.home()).await) {
            (_, Where::Gone(disk)) => format!("Flyback's home, the disk {disk}, was pulled out"),
            (Fault::Full, Where::Disk(disk)) => format!("the disk {disk} is full"),
            (why, _) => format!("{why}"),
        };
        return Err(format!("save: {title} isn't saved: {why}"));
    }
    Ok(say(format!("{title} is saved in place {place}. load {place} goes back to it")))
}

async fn go(ctx: &Ctx, name: Option<String>) -> Res<Input> {
    let wanted = match name {
        Some(name) => match meant(ctx, "go", &name).await? {
            Meant::Game(open) => Some(open),
            Meant::Program(one) => return Ok(bring(ctx, one.number)),
        },
        // Without one in front the one used last is meant.
        None => {
            let open = ctx.now(|w| w.opened()).await;
            let last = ctx.port.borrow().rack.borrow().all.last().map(|o| o.number);
            if let Some(number) = last.filter(|_| open.is_empty()) {
                return Ok(bring(ctx, number));
            }
            open.into_iter().next().filter(|o| !o.front)
        }
    };
    ctx.port.borrow_mut().leaving = true;
    let gone = match wanted.filter(|o| !o.front) {
        None => ctx.now(|w| w.go_on()).await.map_err(|_| String::from("go: nothing is frozen")),
        Some(open) => {
            let id = open.id;
            let gone = ctx.world(move |w| w.bring(id)).await.map_err(|f| format!("{}: {f}", open.title));
            if gone.is_ok() {
                ctx.out(Out::Started { id: Some(id), title: open.title, path: None });
            }
            gone
        }
    };
    ctx.port.borrow_mut().leaving = gone.is_ok();
    gone.map(|()| none())
}

/// All files in these, folders with those in them.
async fn below(ctx: &Ctx, starts: Vec<Found>) -> Res<Vec<Found>> {
    let mut all = Vec::new();
    let mut find = Find::on(ctx, starts, Wanted { test: Some(Test::Folder(false)), ..Wanted::default() });
    while let Some(streams::Batch::Things(things)) = find.next().await? {
        all.extend(things.into_iter().filter_map(|t| if let Thing::Entry(f) = t { Some(f) } else { None }));
        few(all.len())?;
    }
    Ok(all)
}

async fn grep(ctx: &Ctx, mut args: Args, input: Option<Input>, last: bool) -> Res<Input> {
    let flags = core::mem::take(&mut args.flags);
    let has = |c: char| flags.iter().any(|f| f.0 == c);
    let number = |c: char| match flags.iter().rev().find(|f| f.0 == c) {
        None => Ok(None),
        Some((_, n)) => n.parse::<usize>().map(Some).map_err(|_| format!("grep: -{c} {n} isn't a number")),
    };
    let mut patterns: Vec<String> = flags.iter().filter(|f| f.0 == 'e').map(|f| f.1.clone()).collect();
    if patterns.is_empty() {
        if args.words.is_empty() {
            return Err(format!("grep: which text? {}", args.usage()));
        }
        patterns.push(args.words.remove(0).text);
    }
    let mut finds = Vec::new();
    for p in patterns.iter().flat_map(|p| p.split('\n')) {
        finds.push(if has('F') { Regex::text(p, has('i')) } else { Regex::new(p, has('E'), has('i')).map_err(|why| format!("grep: {why}"))? });
    }
    let whole = has('r') || has('R');
    if whole && args.words.is_empty() {
        args.words.push(Word { text: ".".into(), quoted: true });
    }
    // What a pattern has found may be a folder: there is no text in it.
    let pattern = args.words.len() > 1 || args.words.iter().any(|w| !w.quoted && path::is_pattern(&w.text));
    let silent = has('s');
    let told = ctx.port.borrow().faults.len();
    let pipe = args.words.iter().position(|w| w.text == "-" && !w.quoted).filter(|_| input.is_some());
    let mut named = match pipe {
        _ if args.words.is_empty() => Vec::new(),
        None => match starts(ctx, &args.words).await {
            Err(_) if silent => return Err(String::new()),
            named => named?,
        },
        Some(at) => {
            let mut named = Vec::new();
            for (i, w) in args.words.iter().enumerate() {
                if i == at {
                    named.push(Found::new(crate::grep::PIPE.into(), Entry { name: "(standard input)".into(), kind: Kind::File, size: 0, time: 0 }));
                    continue;
                }
                match starts(ctx, core::slice::from_ref(w)).await {
                    Ok(some) => named.extend(some),
                    Err(why) => ctx.fault(why),
                }
            }
            named
        }
    };
    if silent {
        // The code still says it.
        ctx.port.borrow_mut().faults.iter_mut().skip(told).for_each(String::clear);
    }
    let several = args.words.len() > 1 || named.len() > 1;
    if whole {
        named = below(ctx, named).await?;
    } else if pattern {
        named.retain(|f| !f.is_folder());
    } else if let Some(f) = named.iter().find(|f| f.is_folder()) {
        return Err(says(&f.path, &Fault::IsAFolder));
    }
    let input = match input {
        input if pipe.is_some() => input,
        _ if !named.is_empty() || !args.words.is_empty() => None,
        Some(input) => Some(input),
        None => return Err(format!("grep: which file? {}", args.usage())),
    };
    let around = number('C')?.unwrap_or(0);
    let how = How {
        finds, without: has('v'), word: has('w'), line: has('x'), numbers: has('n'), count: has('c'), only: has('o'), most: number('m')?,
        names: if has('l') || has('q') { Some(true) } else { has('L').then_some(false) },
        named: has('H') || (several || whole) && !has('h'),
        before: number('B')?.unwrap_or(around).min(MOST_AROUND), behind: number('A')?.unwrap_or(around).min(MOST_AROUND),
    };
    let mut hits = Grep::on(ctx, input, named, how, last);
    if has('q') {
        if hits.next().await?.is_some() {
            ctx.code(0);
        }
        return Ok(none());
    }
    Ok(hits)
}

async fn sed(ctx: &Ctx, mut args: Args, input: Option<Input>) -> Res<Input> {
    let flags = core::mem::take(&mut args.flags);
    let has = |c: char| flags.iter().any(|f| f.0 == c);
    let mut script = String::new();
    for (c, value) in flags.iter().filter(|f| matches!(f.0, 'e' | 'f')) {
        let more = if *c == 'e' { value.clone() } else { small_text(ctx, "sed", value).await? };
        script += &(more + "\n");
    }
    if script.is_empty() {
        if args.words.is_empty() {
            return Err(format!("sed: what is to be done? {}", args.usage()));
        }
        script = args.words.remove(0).text;
    }
    let extended = has('E') || has('r');
    if !has('i') {
        return Sed::on(ctx, read_from(ctx, &args, input).await?, &script, has('n'), extended, false);
    }
    let files = files(ctx, &args.words).await?;
    if files.is_empty() {
        return Err(format!("sed: -i which file? {}", args.usage()));
    }
    let ending = flags.iter().rfind(|f| f.0 == 'I').map(|f| f.1.as_str());
    if ending.is_some_and(|e| e.contains(['/', '*'])) {
        return Err(format!("sed: -i.bak has only an ending behind it. {}", args.usage()));
    }
    let several = files.len() > 1;
    for f in files {
        if let Some(ending) = ending.filter(|_| !f.is_folder()) {
            copy_file(ctx, &f.path, &format!("{}{ending}", f.path), true, &mut Done::default()).await?;
        }
        // It is read to its end before the new one takes its place.
        let reads = core::mem::take(&mut ctx.port.borrow_mut().reads);
        let new = async {
            let new = Sed::on(ctx, Files::of(ctx, vec![f.clone()])?, &script, has('n'), extended, several)?;
            ctx.port.borrow_mut().reads.clear();
            streams::store(ctx, new, &f.path, false).await
        };
        let done = new.await;
        ctx.port.borrow_mut().reads = reads;
        done?;
    }
    Ok(none())
}

async fn awk(ctx: &Ctx, mut args: Args, input: Option<Input>) -> Res<Input> {
    let mut rest = core::mem::take(&mut args.words);
    let (mut values, mut program) = (Vec::new(), String::new());
    for (c, value) in core::mem::take(&mut args.flags) {
        match c {
            'F' => values.push(("FS".into(), if value == "t" { "\t".into() } else { value })),
            'v' => {
                let (name, value) = value.split_once('=').ok_or("awk: -v is like -v x=5")?;
                values.push((name.into(), value.into()));
            }
            _ => program += &(small_text(ctx, "awk", &value).await? + "\n"),
        }
    }
    if program.is_empty() {
        if rest.is_empty() {
            return Err(format!("awk: what is to be done? {}", args.usage()));
        }
        program = rest.remove(0).text;
    }
    let program = crate::awk::parse(&program)?;
    let words = rest.iter().map(|w| w.text.clone()).collect();
    if program.only_begins() {
        rest.clear();
    }
    let mut sources = Vec::new();
    let mut input = input;
    for w in &rest {
        if let Some((name, value)) = w.text.split_once('=').filter(|(name, _)| crate::syntax::is_name(name)) {
            sources.push(Source::Set(name.into(), value.into()));
        } else if w.text == "-" && let Some(input) = input.take() {
            sources.push(Source::File("-".into(), input));
        } else {
            let found = match starts(ctx, core::slice::from_ref(w)).await {
                Ok(found) => found,
                Err(why) => {
                    ctx.fault(why);
                    // There was one, so it doesn't wait for the pipe.
                    sources.push(Source::File(w.text.clone(), none()));
                    continue;
                }
            };
            for f in found {
                sources.push(Source::File(f.entry.name.clone(), Files::of(ctx, vec![f])?));
            }
        }
    }
    if !sources.iter().any(|s| matches!(s, Source::File(..))) && let Some(input) = input {
        sources.push(Source::File(String::new(), input));
    }
    let ctx = ctx.clone();
    Ok(more::made(|mouth| crate::awk::run(ctx, program, sources, values, words, mouth)))
}

/// A script for `sed` or `awk` out of a file.
async fn small_text(ctx: &Ctx, command: &str, name: &str) -> Res<String> {
    let found = ctx.find(&ctx.whole(name)).await?;
    let (mut bytes, mut input) = (Vec::new(), Files::of(ctx, vec![found])?);
    while let Some(batch) = input.next().await? {
        bytes.extend(batch.bytes());
        if bytes.len() > crate::syntax::LARGEST {
            return Err(format!("{command}: {name} is too large for a script"));
        }
    }
    Ok(text::decode(&bytes))
}

pub fn setting_name(all: &'static [&'static str], typed: &str) -> Option<&'static str> {
    all.iter().copied().find(|s| path::same(s, typed))
}

/// The size of the letters by what comes of it. Whether 80 fit is up to the picture, so it tells how many there are.
async fn columns(ctx: &Ctx, args: Args) -> Res<Input> {
    const LETTERS: &str = "letters";
    let now = ctx.now(|w| w.setting(LETTERS)).await.ok_or("columns: can't be set now")?;
    let large = match args.words.first().map(|w| w.text.as_str()) {
        None => now.value == 2,
        Some(n @ ("40" | "80")) => {
            let value = if n == "40" { 2 } else { 1 };
            ctx.now(move |w| w.set(LETTERS, value)).await.map_err(|f| format!("columns: {f}"))?;
            // The screen takes them in the next turn.
            for _ in 0..3 {
                pause().await;
            }
            value == 2
        }
        Some(_) => return Err(format!("columns: 40 or 80. {}", args.usage())),
    };
    let there = ctx.port.borrow().screen;
    Ok(match (large, there) {
        (false, ..80) => say(format!("{there}: this picture has no room for 80")),
        (true, ..40) => say(format!("{there}: this picture has no room for 40")),
        _ if args.words.is_empty() => say(format!("{there}")),
        _ => none(),
    })
}

pub async fn assign(ctx: &Ctx, name: &str, value: &str) -> Res<()> {
    let typed = String::from(name);
    if let Some(name) = ctx.now(move |w| setting_name(w.settings(), &typed)).await {
        return settings::change(ctx, name, value).await;
    }
    let found = ctx.find(&ctx.whole(name)).await?;
    if found.entry.kind != Kind::Value {
        return Err(format!("{}: isn't a value. echo text > file writes a file", path::shown(&found.path)));
    }
    ctx.write(&found.path, 0, value.into()).await
}

/// The line that does what choosing a thing means.
pub fn line_for(folder: &str, target: &Target) -> Option<String> {
    let (path, command) = match target {
        Target::Line(line) => return Some(line.clone()),
        Target::Path(path, kind) => match kind {
            // One that is open: `/open/Galaga`
            Kind::Folder if path::same(path::parent(path), "/open") => return Some(format!("go {}", parse::quote(path::name(path), false))),
            Kind::Folder => (path, "ls"),
            Kind::Game | Kind::State => (path, "run"),
            Kind::File => (path, if is_script(path::name(path)) { "run" } else { "cat" }),
            Kind::Value => return None,
        },
    };
    Some(format!("{command} {}", parse::quote(&path::typed(folder, path), false)))
}

/// As a listing for the line.
pub async fn named(ctx: &Ctx, names: &Names) -> Vec<Entry> {
    let all: Vec<String> = match names {
        Names::Dial => crate::dial::names(ctx).await,
        Names::Modes => ctx.now(|w| w.modes()).await.0.iter().map(|m| m.0.into()).collect(),
        Names::Options => ctx.now(|w| w.options()).await.iter().map(|o| o.name.into()).collect(),
        Names::Values(of) => {
            let options = ctx.now(|w| w.options()).await;
            options.iter().find(|o| o.name.eq_ignore_ascii_case(of)).map_or(Vec::new(), |o| o.values.iter().map(|v| (*v).into()).collect())
        }
        Names::Words { of, first, before } => {
            let (of, first, before) = (of.clone(), first.clone(), *before);
            ctx.now(move |w| setting_name(w.settings(), &of).map_or(Vec::new(), |n| settings::words(w, n, &first, before))).await
        }
    };
    all.into_iter().map(|name| Entry { name, kind: Kind::Value, size: 0, time: 0 }).collect()
}

/// The card's own speed is 12 MB/s.
const BYTES_A_SECOND: u64 = 8_000_000;

/// Whether it may go on: a text in a program that stands still may not be on the card yet.
pub async fn may_lose(ctx: &Ctx, command: &str, buttons: &[&str]) -> Res<bool> {
    let open = ctx.port.borrow().rack.borrow().all.iter().find_map(|o| Some((o.unsaved.clone()?, o.number)));
    let Some((file, number)) = open else { return Ok(true) };
    if ctx.sure || !is_seen(ctx) {
        return Err(format!("{command}: {file} is still open and isn't saved: go {number} leads there, kill -9 {number} gives it up"));
    }
    Ok(ctx.ask(format!("{file} is still open and isn't saved."), buttons).await == 1)
}

/// It asks before something is lost, if there is somebody to be asked.
async fn power_off(ctx: &Ctx) -> Res<Input> {
    if ctx.sure && !ctx.elsewhere {
        return Err("poweroff: not in a script: nobody could switch it on again from here".into());
    }
    if !may_lose(ctx, "poweroff", LOSE).await? {
        return Ok(none());
    }
    let mut anyway = false;
    while let Err(why) = ctx.world(move |w| w.power_off(anyway)).await {
        if anyway || ctx.sure || !is_seen(ctx) {
            return Err(format!("poweroff: {why}"));
        }
        if ctx.ask(format!("{why}."), LOSE).await != 1 {
            return Ok(none());
        }
        anyway = true;
    }
    Ok(say(if anyway { "It switches off" } else { "Everything is stored. It switches off" }))
}

async fn grow(ctx: &Ctx) -> Res<Input> {
    let plan = ctx.world(|w| w.growth()).await.map_err(|f| format!("grow: {f}"))?;
    let room = ctx.world(|w| w.room("/")).await.map_err(|f| format!("grow: {f}"))?;
    // Read, written, and both read again to compare them.
    let seconds = 20 + (4 * room.all.saturating_sub(room.free) + plan.fixed) / BYTES_A_SECOND;
    let time = if seconds < 100 { format!("{} seconds", seconds.next_multiple_of(10)) } else { format!("{} minutes", seconds.div_ceil(60)) };
    let before = plan.last.map_or(String::new(), |why| format!("Last time it came to nothing: {why}. "));
    let question = format!(
        "{before}The files have {} now, and would have {}. They are copied to a new partition and compared, about {time}. The device restarts for it, and once more. Nothing is lost if the power goes, but a copy of what matters to you, on a PC, is wise.",
        text::size(plan.now), text::size(plan.then),
    );
    if ctx.ask(question, GROW).await != 1 {
        return Ok(none());
    }
    ctx.world(|w| w.grow()).await.map_err(|f| format!("grow: {f}"))?;
    Ok(say("It restarts"))
}
