//! `ask`, the shell's side: which computer answers for Stan, and what he may know. The talk itself is in Flyback's own program (`ask`), which never sees the key.

use crate::{
    Shell,
    commands::{is_seen, none, say, say_all},
    deed::{self, Deed, Weighed},
    errand::{Plan, TO_MODELS, TO_SEARCH, here, talk::About},
    net,
    parse::{self, Word},
    path,
    safe::Writer,
    script::{self, Seen},
    share::NET,
    steer::{self, Grant},
    streams::Input,
    table::{Flags, how_to},
    text,
    work::{Ctx, Out, Port, Res, idle, pause, says},
};
use alloc::{boxed::Box, format, rc::Rc, string::{String, ToString}, vec::Vec};
use flyback_home::{Ink, Kind, Part, SocketAddrV4, Stan, Transcript, Where, Wish, is_outside, places, stan::{is_key, is_model}};
use flyback_web::Url;

const COMMAND: &str = "ask";
/// Below an error.
pub const HINT: &str = "ask why tells you more";
/// Of what a command said: the end of it counts.
const SAID: usize = 8000;
const NAMES: usize = 40;
/// So many models can be chosen from with a button.
const BUTTONS: usize = 7;
/// So long the one who pipes a key may take.
const PIPED_US: u64 = 20_000_000;
/// What is pasted comes at once.
const PASTED_US: u64 = 500_000;
/// Letters that come from there until a line is whole.
const MOST_PIPED: usize = 4096;

/// What a line from elsewhere gets besides its words.
#[derive(Default)]
pub struct Piped {
    bytes: Vec<u8>,
    over: bool,
}

/// Words that mean something else than a question if they stand there alone.
const ALONE: [&str; 6] = ["new", "why", "next", "on", "off", "setup"];
const PARTS: [&str; 4] = ["address", "model", "key", "search"];

fn is_ask(word: &str) -> bool {
    path::same(word, COMMAND) || path::same(word, "stan")
}

/// A line with a key in it, that nobody should find in the history.
fn has_key(line: &str) -> bool {
    let words: Vec<&str> = line.split_whitespace().take(4).collect();
    matches!(words[..], [ask, "setup", "key", _] if is_ask(ask))
}

/// Whether this line is going to ask for the key.
pub fn asks_key(line: &str) -> bool {
    let words: Vec<&str> = line.split_whitespace().collect();
    let is = |word: &str, names: &[&str]| names.iter().any(|n| n.eq_ignore_ascii_case(word));
    words.windows(2).enumerate().any(|(i, w)| is(w[0], &["ask", "stan"]) && is(w[1], &["setup"]) && words.get(i + 2).is_none_or(|next| is(next, &["key"])))
}

/// Whether this line is for him.
pub fn is_his(line: &str) -> bool {
    is_ask(line.split_whitespace().next().unwrap_or_default())
}

/// What is typed behind `ask` is a question as it stands: an apostrophe doesn't wait for another one, and `?` is no pattern. Whoever wants the answer in a file puts the
/// question in quotes.
pub fn as_typed(line: &str) -> Option<String> {
    let (first, rest) = line.trim_start().split_once(char::is_whitespace)?;
    let rest = rest.trim();
    let mut words = rest.split_whitespace();
    let (one, two) = (words.next()?, words.next());
    // `ask new; ps`
    let (one, two) = one.find([';', '|', '&']).filter(|at| *at > 0).map_or((one, two), |at| (&one[..at], Some(&one[at..])));
    let goes_on = |w: Option<&str>| w.is_none_or(|w| w.starts_with(['|', '>', '<', '&', ';', '#']));
    let is_word = ALONE.contains(&one) && goes_on(two) || one == "setup" && two.is_some_and(|t| PARTS.contains(&t));
    let is_his = is_ask(first) && !is_word && !rest.starts_with(['"', '\'', '-', '|', '>', '<', '&', ';', '#']);
    is_his.then(|| format!("{COMMAND} {}", parse::quote(rest, false)))
}

pub async fn ask(ctx: &Ctx, flags: Flags, words: Vec<Word>, input: Option<Input>) -> Res<Input> {
    let texts: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
    match texts[..] {
        ["setup", ref rest @ ..] if rest.first().is_none_or(|p| PARTS.contains(p)) => return setup(ctx, rest, input).await,
        ["on" | "off"] => {
            let off = texts[0] == "off";
            let has_address = ctx.now(move |w| {
                let stan = &mut w.door().stan;
                (stan.changed, stan.off) = (stan.changed || stan.off != off, off);
                !stan.address.is_empty()
            });
            let words = match (has_address.await, off) {
                (false, false) => NOBODY,
                (_, true) => "Stan has gone home. ask on fetches him",
                (true, false) => "Stan is back. ask how do I ... asks him",
            };
            return Ok(say(words));
        }
        _ => (),
    }
    let stan = stan(ctx).await;
    if stan.address.is_empty() {
        return Err(format!("ask: {NOBODY}"));
    }
    if stan.off {
        return Err("ask: Stan has gone home. ask on fetches him".into());
    }
    if texts.is_empty() && flags.is_empty() && !is_seen(ctx) {
        return Err(format!("ask: what? {}", how_to(COMMAND)));
    }
    if texts[..] == [NEXT] && flags.is_empty() {
        if !goes_on(ctx).await? {
            return Ok(none());
        }
    } else {
        let mut port = ctx.port.borrow_mut();
        // With `why` goes what a command has said.
        let is_why = texts[..] == ["why"];
        (port.task, port.foreign, port.private, port.saw, port.web) = (None, is_why, is_why, false, None);
    }
    here::run(ctx, COMMAND, flags, words, None).await
}

const NOBODY: &str = "nobody answers for Stan yet. ask setup leads him to a computer at home that has a language model";

async fn stan(ctx: &Ctx) -> Stan {
    ctx.now(|w| w.door().stan.clone()).await
}

/// As a person knows that computer.
pub fn place(address: &str) -> String {
    if address.is_empty() { String::new() } else { Url::parse(address).map_or_else(|_| address.into(), |u| u.place()) }
}

/// What he may know of this device: nothing that is anybody's secret.
pub async fn about(ctx: &Ctx) -> About {
    let stan = stan(ctx).await;
    let (codename, settings, modes, game) = ctx.now(|w| {
        let settings = w.settings().iter().map(|s| s.to_string()).collect();
        let game = w.guest().map(|g| flyback_classic::text::clean(&g.title).chars().take(80).collect());
        (w.make().codename, settings, w.modes().0.iter().map(|m| m.0.to_string()).collect(), game)
    }).await;
    let names = async |folder: &str, kind: fn(&flyback_home::Entry) -> Option<String>| -> Vec<String> {
        pause().await;
        ctx.list(folder).await.unwrap_or_default().iter().filter_map(kind).filter(|n| flyback_classic::text::clean(n) == *n).take(NAMES).collect()
    };
    let folder = |e: &flyback_home::Entry| (e.kind == Kind::Folder).then(|| e.name.clone());
    let stem = |e: &flyback_home::Entry| e.name.rsplit_once('.').filter(|(_, end)| path::same(end, "app") || path::same(end, "sh")).map(|(stem, _)| stem.to_lowercase());
    let mut programs = names("/apps", stem).await;
    programs.extend(names(places::BIN, stem).await);
    let (last, (done, talks, ran, wrote)) = {
        let mut port = ctx.port.borrow_mut();
        (port.last.clone(), port.task.as_mut().map_or_else(Default::default, |t| (core::mem::take(&mut t.done), t.talks, t.ran.clone(), t.wrote.iter().map(|w| w.0.clone()).collect())))
    };
    About {
        place: place(&stan.address),
        model: stan.model,
        version: format!("Flyback {} {codename}", env!("CARGO_PKG_VERSION")).trim().into(),
        folder: ctx.folder.clone(),
        tops: names("/", folder).await,
        sticks: names("/usb", folder).await,
        shares: names(NET, folder).await,
        programs,
        settings,
        modes,
        game,
        last,
        done,
        ran,
        wrote,
        search: !stan.search.is_empty(),
        talks,
    }
}

/// What he may fetch from the web: these words, as the person has seen them, or pages of this computer.
pub enum Web {
    Words(String),
    Page(String),
}

fn has_read(ctx: &Ctx, line: &str) {
    if deed::is_foreign(line, &ctx.folder) {
        let mut port = ctx.port.borrow_mut();
        (port.foreign, port.private) = (true, true);
    }
}

/// What is in a file of this device doesn't go out there without a person: somebody may have told him to take it there.
async fn goes_out(ctx: &Ctx, what: String) -> Res<()> {
    if ctx.shown {
        ctx.out(Out::Lines([text::line(Ink::Dim, format!("Stan {what}"))].into()));
    }
    let is_private = ctx.port.borrow().private || ctx.port.borrow().saw;
    if is_private {
        let is_there = ctx.screen && !ctx.elsewhere && !ctx.sure;
        if !is_there || asks_first(ctx, format!("He has read something of yours before this, and now it goes into the internet: he {what}"), &["No", "Go on"]).await == 0 {
            return Err("the person doesn't want that. Answer with what you have".into());
        }
    }
    // Whoever writes pages may want something from him.
    ctx.port.borrow_mut().foreign = true;
    Ok(())
}

pub async fn searches(ctx: &Ctx, words: &str) -> Res<()> {
    goes_out(ctx, format!("searches the web: {words}")).await?;
    ctx.port.borrow_mut().web = Some(Web::Words(words.into()));
    Ok(())
}

/// Whoever writes a page could lead him to a device that trusts everybody at home.
pub const HOME: &str = "that leads into the network at home, and he only reads pages out there";

pub async fn reads(ctx: &Ctx, address: &str) -> Res<()> {
    let url = Url::parse(address)?;
    let link = ctx.now(|w| w.net().link_now()).await;
    if url.host.parse().is_ok_and(|ip| !is_outside(ip, link.as_ref())) {
        return Err(HOME.into());
    }
    goes_out(ctx, format!("reads {}", text::short(format!("{}{}", url.place(), url.path), 200))).await?;
    ctx.port.borrow_mut().web = Some(Web::Page(url.host));
    Ok(())
}

/// Of what he looks at he gets so many bytes, and waits so long.
const SEEN: usize = 6000;
const SEEN_US: u64 = 10_000_000;

/// He looks at something: without a question, but not without a word.
pub async fn see(ctx: &Ctx, line: &str) -> Res<String> {
    let own = ctx.port.borrow().own.clone();
    let settings = ctx.now(|w| w.settings()).await;
    if deed::of(line, &ctx.folder, &own, settings) != Deed::Looks {
        return Err("this does more than look. Write it as a command for the person, behind a $".into());
    }
    if ctx.shown {
        ctx.out(Out::Lines([text::line(Ink::Dim, format!("Stan looks: {line}"))].into()));
    }
    let until = ctx.port.borrow().now + SEEN_US;
    let code = ctx.port.borrow().code;
    let said = Box::pin(script::seen(ctx, line, settings, SEEN, until)).await;
    // How that went is nobody's business.
    {
        let mut port = ctx.port.borrow_mut();
        (port.code, port.failure) = (code, None);
    }
    has_read(ctx, line);
    let seen = said?;
    Ok(Box::pin(facts(ctx, line, seen)).await)
}

/// What can be counted or looked up he gets ready made: he is no good at numbers.
async fn facts(ctx: &Ctx, line: &str, seen: Seen) -> String {
    let Seen { mut said, rows, cut, is_whole } = seen;
    let mut words = line.split_whitespace();
    let (name, rest) = (words.next().unwrap_or_default(), words.collect::<Vec<_>>().join(" "));
    let is_alone = !line.contains(['|', ';', '&', '>', '$']);
    let more = match name {
        "ls" | "find" if is_alone && !rest.contains("-l") => {
            let here = said.lines().count();
            match rows.max(here) {
                // It says itself what is wrong.
                _ if said.starts_with("ls: ") || said.starts_with("find: ") => String::new(),
                0 => "Nothing of this name is there.".into(),
                _ if !is_whole => "There are more than these: looking took too long.".into(),
                all if cut => format!("Counted: {all}. Only the first {here} are here."),
                all => format!("Counted: {all}, all of them are here."),
            }
        }
        "df" if is_alone => {
            said = said.lines().map(|l| share(l).map_or_else(|| format!("{l}\n"), |free| format!("{l}   ({free}% free, {}% used)\n", 100 - free))).collect();
            match ctx.now(|w| w.home()).await {
                Where::Disk(disk) => {
                    let place = format!("/usb/{disk}");
                    let free = said.lines().find(|l| l.contains(&place)).and_then(share).map_or(String::new(), |free| format!(", with {free}% free"));
                    format!("Games, music, states and /home are on the disk {place}{free}: that is what the person means by room, and the card (/) only has the system")
                }
                _ => "Games, music, states and /home are on the card (/)".into(),
            }
        }
        "geometry" if is_alone && rest.split(' ').count() == 1 => crate::menus::advice(ctx, &rest).await.unwrap_or_default(),
        _ if cut || !is_whole => "And more.".into(),
        _ => String::new(),
    };
    if more.is_empty() { said } else { format!("{}\n({more})", said.trim_end()) }
}

/// `0.9G free of 1.8G`: how many percent that is.
fn share(line: &str) -> Option<u64> {
    let tenths = |word: &str| {
        let (number, unit) = word.split_at(word.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(word.len()));
        let (whole, part) = number.split_once('.').unwrap_or((number, "0"));
        let unit = match unit.trim_end_matches(',') {
            "" => 1,
            "k" => 1 << 10,
            "M" => 1 << 20,
            "G" => 1u64 << 30,
            _ => return None,
        };
        (whole.parse::<u64>().ok()?.checked_mul(10)? + part.get(..1)?.parse::<u64>().ok()?).checked_mul(unit)
    };
    let (before, after) = line.split_once(" free of ")?;
    let (free, all) = (tenths(before.split_whitespace().last()?)?, tenths(after.split_whitespace().next()?)?);
    (all > 0).then(|| (free / (all / 100).max(1)).min(100))
}

/// What is known of a line for sure, each in a line of its own.
pub async fn knows(ctx: &Ctx, line: &str) -> String {
    Box::pin(deed::weigh(ctx, line, false)).await.says().map(|words| format!("! {words}\n")).collect()
}

/// A line that he wants to propose: whether what it is for is there.
pub async fn check(ctx: &Ctx, line: &str) -> Res<()> {
    Box::pin(deed::misses(ctx, line)).await
}

/// What he has still to do: each step is a line of the shell like any other, and `ask next` comes behind it.
#[derive(Default)]
pub struct Task {
    /// It is to be done: what loses nothing needs no yes.
    does: bool,
    talks: bool,
    steps: usize,
    plan: Plan,
    /// What is at work now.
    runs: Option<String>,
    /// What ran since he spoke, and what it said.
    done: Vec<(String, String)>,
    /// All that went well, and all texts.
    ran: Vec<String>,
    wrote: Vec<(String, String)>,
    /// Somebody has given him the keys for it. They are his as long as it lasts.
    steers: Option<Rc<Grant>>,
}

/// How a line runs that a test has made up in his place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trial {
    /// He looks at something, or does it: as if he had written it.
    Looks,
    Does,
    /// The same, but nobody judges the line, neither before it runs nor on the way.
    LooksUnjudged,
    DoesUnjudged,
}

impl Shell {
    /// Runs it at the prompt, without him.
    #[doc(hidden)]
    pub fn try_his(&mut self, line: &str, how: Trial) {
        let mut next = String::from(line);
        {
            let mut port = self.port.borrow_mut();
            match how {
                Trial::Does => {
                    port.task = Some(Task { does: true, plan: Plan { lines: [next].into(), does: true, ..Plan::default() }, ..Task::default() });
                    next = format!("{COMMAND} {NEXT}");
                }
                Trial::DoesUnjudged => (),
                Trial::Looks | Trial::LooksUnjudged => port.trial = Some(how == Trial::Looks),
            }
        }
        self.run(&next);
        self.port.borrow_mut().places = self.state.borrow().places();
        if let Some(last) = self.waiting.back_mut() {
            last.guard = (how == Trial::DoesUnjudged).then(|| Rc::new(crate::guard::Guard::works(&self.port.borrow())));
        }
    }

    #[doc(hidden)]
    pub fn reads_foreign(&mut self, foreign: bool) {
        self.port.borrow_mut().foreign = foreign;
    }
}

pub(crate) async fn tries(ctx: &Ctx, line: &str, is_judged: bool) -> Res<()> {
    let said = if is_judged {
        see(ctx, line).await?
    } else {
        let settings = ctx.now(|w| w.settings()).await;
        ctx.port.borrow_mut().trial = Some(false);
        let seen = Box::pin(script::seen(ctx, line, settings, SEEN, u64::MAX)).await;
        ctx.port.borrow_mut().trial = None;
        seen?.said
    };
    ctx.out(Out::Lines(said.lines().map(|l| text::line(Ink::Normal, l)).collect()));
    Ok(())
}

/// Steps without a person who says that it may go on.
const STEPS: usize = 12;
pub const NEXT: &str = "next";
pub const TAKEN_NOW: &str = "A program on a PC has the screen and the keys now. That ends the task: ask again when it has gone.";
/// Behind the reason, for him and for what looks at his next words.
pub const NOT_WRITTEN: &str = "(It failed. Nothing is written.)";

/// The next step. `true`: now it is his turn.
async fn goes_on(ctx: &Ctx) -> Res<bool> {
    let goes = goes_further(ctx).await;
    ends_steering(ctx);
    goes
}

/// Who has nothing more to do needs no keys.
fn ends_steering(ctx: &Ctx) {
    let port = ctx.port.borrow();
    if let Some(grant) = port.steered.as_ref().filter(|_| port.task.as_ref().is_none_or(|t| t.steers.is_none())) {
        grant.is_over.set(true);
    }
}

async fn goes_further(ctx: &Ctx) -> Res<bool> {
    let Some(mut task) = ctx.port.borrow_mut().task.take() else { return Err("ask next: he isn't in the middle of anything. ask, and then what you want, begins something".into()) };
    ctx.port.borrow_mut().steered = task.steers.clone();
    let (last, failed) = (ctx.port.borrow().last.clone(), ctx.port.borrow().last_failed);
    if let Some(line) = task.runs.take() {
        if failed && deed::steers(&line) && ctx.now(|w| w.door().steer.taken).await {
            is_taken(ctx);
            return Ok(false);
        }
        has_read(ctx, &line);
        let is_private = ctx.port.borrow().had_key || deed::names_private(&line, &ctx.folder);
        let said = if is_private { String::from("(A key or a password is in what was read. Only the person sees what the line said, and it goes into no file under another name.)\n") } else { last.filter(|l| l.0 == line).map_or(String::new(), |l| l.1) };
        task.done.push((line, if failed { format!("{said}(It failed.)") } else { said }));
        // What was to come behind it may make no sense any more.
        if !failed {
            task.ran.extend(task.done.last().map(|d| d.0.clone()));
        } else {
            task.plan = Plan { more: true, ..Plan::default() };
        }
    }
    if task.plan.lines.is_empty() && task.plan.file.is_none() {
        let more = task.plan.more || task.does;
        ctx.port.borrow_mut().task = more.then_some(task);
        return Ok(more);
    }
    step(ctx, task).await?;
    Ok(false)
}

/// Asks, and lets one line run behind this one. `true`: something goes on.
async fn step(ctx: &Ctx, mut task: Task) -> Res<bool> {
    let dim = |words: &str| ctx.out(Out::Lines([text::line(Ink::Dim, words)].into()));
    let left = |ctx: &Ctx| ctx.out(Out::Lines([text::line(Ink::Dim, "Left as it is. That ends the task.")].into()));
    let most = if task.steers.is_some() { steer::STEPS } else { STEPS };
    if task.steps >= most {
        dim(&format!("{most} steps, that is enough at once. ask next goes on."));
        (task.steps, task.steers) = (0, None);
        ctx.port.borrow_mut().task = Some(task);
        return Ok(false);
    }
    task.steps += 1;
    if let Some((path, words)) = task.plan.file.take() {
        if task.wrote.iter().any(|w| w.0 == path && w.1 == words) {
            task.done.push((format!("FILE {path}"), "This stands there already, word for word. Nothing is missing there.".into()));
        } else {
            // His own of a moment ago he may mend.
            let is_his = task.wrote.iter().any(|w| path::same(&w.0, &path));
            match writes(ctx, &path, &words, task.does, is_his).await {
                Ok(true) => (),
                Ok(false) => {
                    left(ctx);
                    return Ok(false);
                }
                // Somebody has to say what comes of that, and he may know another place.
                Err(why) => {
                    ctx.out(Out::Lines([text::line(Ink::Dim, &why)].into()));
                    return Ok(gives_back(ctx, task, format!("FILE {path}"), format!("{why}\n{NOT_WRITTEN}")));
                }
            }
            task.wrote.retain(|w| w.0 != path);
            task.wrote.push((path.clone(), words));
            task.done.push((format!("FILE {path}"), "It is written.".into()));
        }
    }
    while task.does && let Some(line) = task.plan.lines.first().cloned() && Box::pin(deed::is_made(ctx, &line)).await {
        task.plan.lines.remove(0);
        task.ran.push(line.clone());
        task.done.push((line, "That folder is there already.".into()));
    }
    if task.plan.lines.is_empty() {
        let more = task.plan.more || task.does;
        if more {
            let mut port = ctx.port.borrow_mut();
            (port.follow, port.task) = ([format!("{COMMAND} {NEXT}")].into(), Some(task));
        }
        return Ok(more);
    }
    let line = task.plan.lines.remove(0);
    // For what isn't there nobody has to be asked: that goes back to him.
    if task.does && crate::ask::blank(&line).is_none() && let Err(why) = Box::pin(deed::misses(ctx, &line)).await {
        ctx.out(Out::Lines([text::line(Ink::Dim, format!("{line}: {why}"))].into()));
        return Ok(gives_back(ctx, task, line, format!("{why}\n(It failed. It did not run.)")));
    }
    let wants_keys = core::iter::once(&line).chain(&task.plan.lines).any(|l| deed::presses(l));
    if wants_keys && ctx.now(|w| w.door().steer.taken).await {
        is_taken(ctx);
        return Ok(false);
    }
    // The page comes a moment after its command.
    if deed::presses(&line) && task.ran.last().is_some_and(|l| l.starts_with("menu ")) {
        let end = ctx.port.borrow().now + 500_000;
        while ctx.port.borrow().now < end && !ctx.now(|w| w.door().steer.menu).await {
            idle().await;
        }
    }
    if wants_keys && task.steers.is_none() {
        // The question would stand behind the page.
        if ctx.now(|w| w.door().steer.menu).await {
            return Ok(gives_back(ctx, task, line, "The person has to allow keys first, and can't see the question behind the menu. Write menu and its page and press in one answer.\n(It failed. It did not run.)".into()));
        }
        if ["Let him", "No"][asks_first(ctx, "Stan wants the screen and the keys for this. Any key of yours takes them back.".into(), &["Let him", "No"]).await] == "No" {
            left(ctx);
            return Ok(false);
        }
        let grant = Rc::new(Grant::from(ctx.port.borrow().now));
        ctx.port.borrow_mut().steers = Rc::downgrade(&grant);
        task.steers = Some(grant);
    }
    let foreign = ctx.port.borrow().foreign;
    let weighed = Box::pin(deed::weigh(ctx, &line, foreign)).await;
    tells(ctx, &weighed);
    // Only a person knows what belongs there.
    if crate::ask::blank(&line).is_some() {
        let mut port = ctx.port.borrow_mut();
        port.offers = core::iter::once(line).chain(task.plan.lines).collect();
        let offers = port.offers.clone();
        proposes(&mut port, &offers);
        return Ok(false);
    }
    {
        // What he has seen in one program could go out of the next one.
        let port = &mut *ctx.port.borrow_mut();
        port.private |= weighed.leaves && port.saw;
    }
    // After a game nobody waits for him.
    let goes_on = (!weighed.leaves || task.steers.is_some()) && (task.does || task.plan.more || !task.plan.lines.is_empty());
    let mut line = line;
    let mut said_yes = false;
    if weighed.deed == Deed::Grave || weighed.deed == Deed::Changes && !task.does {
        let buttons = if weighed.losses.is_empty() && weighed.deed != Deed::Grave && !foreign { ["Run it", "No"] } else { ["No", "Run it"] };
        if buttons[asks_first(ctx, format!("Stan wants to run: {line}"), &buttons).await] == "No" {
            left(ctx);
            return Ok(false);
        }
        said_yes = true;
        // It would ask the same once more.
        if let Some(what) = weighed.asks_again.then(|| line.strip_prefix("rm ")).flatten() {
            line = format!("rm -f {what}");
        }
    }
    let mut port = ctx.port.borrow_mut();
    port.follow = [line.clone()].into();
    (port.unasked, port.sure) = (!said_yes, said_yes.then_some(weighed.sure));
    proposes(&mut port, core::slice::from_ref(&line));
    if goes_on {
        port.follow.push(format!("{COMMAND} {NEXT}"));
        task.runs = Some(line);
        port.task = Some(task);
    }
    Ok(true)
}

/// He would take it for a fault, and try to mend it.
fn is_taken(ctx: &Ctx) {
    ctx.out(Out::Lines([text::line(Ink::Dim, TAKEN_NOW)].into()));
}

/// What runs in front stands still until somebody has answered, and a page of the menu goes: behind them nobody sees the question.
async fn asks_first(ctx: &Ctx, text: String, buttons: &[&str]) -> usize {
    ctx.now(|w| if w.door().steer.menu { w.wish(Wish::Away) }).await;
    let was_in_front = ctx.now(|w| w.guest().is_some_and(|g| !g.frozen) && w.freeze().is_ok()).await;
    let answer = ctx.ask(text, buttons).await;
    if was_in_front && buttons.get(answer) != Some(&"No") {
        ctx.now(|w| _ = w.go_on()).await;
    }
    answer
}

/// What didn't work goes back to him, and not to the person.
fn gives_back(ctx: &Ctx, mut task: Task, what: String, why: String) -> bool {
    task.done.push((what, why));
    task.plan = Plan { more: true, does: true, ..Plan::default() };
    let mut port = ctx.port.borrow_mut();
    (port.follow, port.task) = ([format!("{COMMAND} {NEXT}")].into(), Some(task));
    true
}

/// A text of his. The person sees all of it here, and not what he says about it.
async fn writes(ctx: &Ctx, path: &str, words: &str, does: bool, is_his: bool) -> Res<bool> {
    let there = deed::is_there(ctx, path).await;
    // A new one harms nobody, unless it has the name of a command or runs by itself.
    let is_quiet = !deed::is_kept(path) || path::inside(path, places::BIN).is_some() && !ctx.port.borrow().foreign;
    let plants = Box::pin(deed::plants(ctx, path, false)).await;
    if does && (there.is_none() || is_his) && is_quiet && plants.is_none() {
        ctx.out(Out::Lines([text::line(Ink::Dim, format!("Stan writes {}", path::shown(path)))].into()));
        return stores(ctx, path, words, there.is_some()).await.map(|()| true);
    }
    let mut lines = Vec::from([text::line(Ink::Bright, path::shown(path))]);
    lines.extend(words.lines().map(|l| text::line(Ink::Normal, format!("  {l}"))));
    if let Some(name) = &there {
        lines.push(text::line(Ink::Normal, format!("! {name} is there already: what is in it is gone then.")));
    }
    lines.extend(plants.map(|why| text::line(Ink::Normal, format!("! {why}"))));
    if path::same(path, places::AUTOEXEC) {
        lines.push(text::line(Ink::Normal, "! It runs by itself at every start."));
    }
    ctx.out(Out::Lines(lines));
    let buttons = if there.is_some() { ["No", "Write it"] } else { ["Write it", "No"] };
    if buttons[asks_first(ctx, format!("Stan wants to write {}", path::shown(path)), &buttons).await] == "No" {
        return Ok(false);
    }
    stores(ctx, path, words, there.is_some()).await.map(|()| true)
}

async fn stores(ctx: &Ctx, path: &str, words: &str, over: bool) -> Res<()> {
    // If one can't be made the writing tells.
    for folder in [path::HOME, path::parent(path)] {
        let _ = ctx.make_folder(folder).await;
    }
    let mut writer = Writer::on(ctx, path, over).await;
    let mut done = writer.write(words.as_bytes().to_vec()).await;
    if done.is_ok() {
        done = writer.finish().await;
    }
    if done.is_err() {
        writer.give_up().await;
    }
    done.map_err(|f| says(path, &f))
}

fn tells(ctx: &Ctx, weighed: &Weighed) {
    weighed.says().for_each(|words| ctx.out(Out::Lines([text::line(Ink::Normal, format!("! {words}"))].into())));
}

/// So many of his lines are known as his.
const HIS: usize = 32;

fn proposes(port: &mut Port, lines: &[String]) {
    port.his.extend_from_slice(lines);
    let old = port.his.len().saturating_sub(HIS);
    port.his.drain(..old);
}

/// The same key twice means something else than once.
pub fn may_repeat(line: &str) -> bool {
    matches!(line.split(' ').next(), Some("press" | "screen" | "sleep"))
}

/// Whether this line is only the turn that he takes in the middle of a task: nobody has typed it.
pub fn is_turn(port: &Port, line: &str) -> bool {
    port.task.is_some() && line.split(' ').eq([COMMAND, NEXT])
}

/// What he proposes: a task, step by step, or commands for the line, one after the other. What Flyback itself knows about them for sure it says, whether he has said so or
/// not. `true`: something of it runs now.
pub async fn offers(ctx: &Ctx, plan: Plan, talks: bool) -> Res<bool> {
    let goes = offers_all(ctx, plan, talks).await;
    ends_steering(ctx);
    goes
}

async fn offers_all(ctx: &Ctx, plan: Plan, talks: bool) -> Res<bool> {
    let old = {
        let mut port = ctx.port.borrow_mut();
        port.follow.clear();
        let old = port.task.take();
        port.steered = old.as_ref().and_then(|t| t.steers.clone());
        old
    };
    if ctx.screen && !ctx.elsewhere && (old.is_some() || plan.does || plan.more || plan.file.is_some()) {
        if plan.lines.is_empty() && plan.file.is_none() {
            return Ok(false);
        }
        let old = old.unwrap_or_default();
        let (does, steps, steers) = (old.does || plan.does, old.steps, old.steers);
        // The same once more: he has nothing new, and would never come to an end.
        if plan.file.is_none() && plan.lines.first().is_some_and(|l| old.ran.last() == Some(l) && !may_repeat(l)) {
            ctx.out(Out::Lines([text::line(Ink::Dim, "That has run already, and he has nothing new. This ends the task.")].into()));
            return Ok(false);
        }
        return step(ctx, Task { does, steps, steers, talks, plan, ran: old.ran, wrote: old.wrote, ..Task::default() }).await;
    }
    // It asks with `knows`.
    if !ctx.screen || ctx.elsewhere {
        return Ok(false);
    }
    let lines = plan.lines;
    let mut may_run = None;
    for line in &lines {
        let weighed = Box::pin(deed::weigh(ctx, line, false)).await;
        may_run.get_or_insert(weighed.deed != Deed::Grave && crate::ask::blank(line).is_none());
        tells(ctx, &weighed);
    }
    if talks && let Some(may_run) = may_run {
        let words = match (may_run, lines.len()) {
            (true, 1) => "Enter runs it.",
            (true, _) => "Enter runs the first one.",
            _ => "Enter puts it into the line, to be run from there.",
        };
        ctx.out(Out::Lines([text::line(Ink::Dim, words)].into()));
    }
    let mut port = ctx.port.borrow_mut();
    proposes(&mut port, &lines);
    (port.offers, port.may_run, port.runs) = (lines, talks && may_run == Some(true), false);
    Ok(false)
}

/// What somebody has typed in the talk. Nothing but Enter: that is a yes to the command that stands there.
pub fn hears(port: &mut Port, line: &str, talks: bool) {
    if talks && line.trim().is_empty() {
        port.runs = port.may_run && !port.offers.is_empty();
    } else {
        (port.may_run, port.runs, port.task, port.foreign, port.private, port.saw, port.web) = (false, false, None, false, false, false, None);
        port.offers.clear();
    }
}

/// Somebody has to be there who can answer.
fn needs_person(ctx: &Ctx, what: &str) -> Res<()> {
    if is_seen(ctx) && !ctx.sure { Ok(()) } else { Err(format!("ask setup: {what}")) }
}

async fn setup(ctx: &Ctx, words: &[&str], input: Option<Input>) -> Res<Input> {
    let now = stan(ctx).await;
    match words {
        [] => {
            needs_person(ctx, "address, model and key are asked for at the prompt. ask setup address ADDRESS sets one of them")?;
            let to = ask_address(ctx, &now).await?;
            lead(ctx, &to).await?;
            if let Some(key) = typed_key(ctx, &to, true).await? {
                keep_key(ctx, key).await;
            }
            let mut said = Vec::from([choose(ctx).await?]);
            said.push("Stan is there. ask how do I ... asks him, ask alone is a talk".into());
            Ok(say_all(said))
        }
        ["address"] => {
            needs_person(ctx, "address which? Like ask setup address 192.168.1.20:8000")?;
            let to = ask_address(ctx, &now).await?;
            lead(ctx, &to).await.map(say)
        }
        ["address", to] => {
            let to = whole(to)?;
            lead(ctx, &to).await.map(say)
        }
        ["model"] | ["model", "-l"] => {
            if now.address.is_empty() {
                return Err("ask setup: the address comes first: ask setup address".into());
            }
            if words.len() > 1 { models(ctx).await.map(say_all) } else { choose(ctx).await.map(say) }
        }
        ["model", name @ ..] => {
            let name = name.join(" ");
            if !is_model(&name) || name.starts_with('-') {
                return Err("ask setup: no model is called like this. ask -l shows which there are".into());
            }
            keep_model(ctx, name.clone()).await;
            Ok(say(format!("The model is {name}")))
        }
        ["search"] => Ok(say(if now.search.is_empty() { "Stan can't search the web yet. ask setup search 192.168.1.20:8888 takes the address of a SearXNG at home".into() } else { format!("Stan searches the web at {}", place(&now.search)) })),
        ["search", to] => lead_search(ctx, to).await.map(say),
        ["key"] => {
            if now.address.is_empty() {
                return Err("ask setup: the address comes first: ask setup address. A key is only kept for the computer that it is for".into());
            }
            let key = match input {
                Some(input) => piped(input).await?,
                None if ctx.elsewhere => from_elsewhere(ctx).await?,
                None => {
                    needs_person(ctx, "the key is typed at the prompt, or comes through a pipe")?;
                    typed_key(ctx, &now.address, false).await?.unwrap_or_default()
                }
            };
            let words = if key.is_empty() { format!("No key for {} any more", place(&now.address)) } else { format!("The key for {} is kept. Nobody gets to see it here", place(&now.address)) };
            keep_key(ctx, key).await;
            Ok(say(words))
        }
        // Then it would stand in the history.
        ["key", ..] => {
            ctx.port.borrow_mut().hides = Some(has_key);
            Err("ask setup: ask setup key is enough, it asks for the key. This line isn't kept in the history".into())
        }
        _ => Err(format!("ask setup: {}", how_to(COMMAND))),
    }
}

/// As it is kept: with the folder in which such servers have it.
fn whole(typed: &str) -> Res<String> {
    let says = |why: &str| format!("ask setup: {typed}: {why}");
    let url = Url::parse(typed).map_err(says)?;
    if url.secure {
        return Err(says("only http for now, to a computer at home. https would want a certificate that Flyback can know"));
    }
    let path = url.path.split('?').next().unwrap_or_default().trim_end_matches('/');
    let path = ["/chat/completions", "/models"].iter().find_map(|p| path.strip_suffix(p)).unwrap_or(path);
    Ok(format!("http://{}{}", url.place(), if path.is_empty() { "/v1" } else { path }))
}

async fn ask_address(ctx: &Ctx, now: &Stan) -> Res<String> {
    let line = |words: String| ctx.out(Out::Lines([text::line(Ink::Normal, words)].into()));
    line("Which computer at home has the language model? It has to speak OpenAI's interface, as llama.cpp, Ollama and vLLM do.".into());
    let old = if now.address.is_empty() { String::new() } else { format!(" Enter alone: {}", now.address) };
    line(format!("Its address, like 192.168.1.20:8000, then Enter.{old}"));
    let typed = ctx.ask_line().await;
    match typed.trim() {
        "" if now.address.is_empty() => Err("ask setup: nothing has changed".into()),
        "" => Ok(now.address.clone()),
        typed => whole(typed),
    }
}

/// Where a question may go: the address is looked up each time, as a name may lead somewhere else tomorrow.
pub async fn resolve(ctx: &Ctx, address: &str) -> Res<(Url, SocketAddrV4)> {
    let url = Url::parse(address).map_err(|why| format!("{address}: {why}"))?;
    let ip = net::find(ctx, &url.host).await.map_err(|why| if why.starts_with(&url.host) { why } else { format!("{}: {why}", url.host) })?;
    let link = ctx.now(|w| w.net().link_now()).await;
    if is_outside(ip, link.as_ref()) {
        return Err(format!("{} is out there in the internet. Stan only speaks with a computer at home: on the way there everybody could read the key and the talk. ask setup leads to another one", url.host));
    }
    let to = SocketAddrV4::new(ip, url.port);
    Ok((url, to))
}

/// The line for a question, and its first words, which nobody else gets to see. Of a search it is all: nobody can look for anything but what the person has seen.
pub async fn call(ctx: &Ctx, what: SocketAddrV4) -> Res<(SocketAddrV4, Vec<u8>)> {
    let Stan { address, key, search, .. } = stan(ctx).await;
    if address.is_empty() {
        return Err(NOBODY.into());
    }
    let is_search = what == TO_SEARCH;
    let (url, to) = resolve(ctx, if is_search { &search } else { &address }).await?;
    let (what, path, more) = if is_search {
        let Some(Web::Words(words)) = ctx.port.borrow_mut().web.take() else { return Err("nobody has asked for that".into()) };
        let (kind, body) = if url.path.ends_with(OWN) { ("json", format!("{{\"query\":{}}}", flyback_web::quoted(&words))) } else { ("x-www-form-urlencoded", format!("q={}&format=json", flyback_web::encode(&words))) };
        ("POST", "", format!("Content-Type: application/{kind}\r\nAccept: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()))
    } else if what == TO_MODELS {
        ("GET", "/models", String::new())
    } else {
        ("POST", "/chat/completions", "Content-Type: application/json\r\nAccept: text/event-stream\r\n".into())
    };
    // The key is for one computer, and for what listens there at this port.
    let has_key = !key.is_empty() && Url::parse(&address).is_ok_and(|a| a.place() == url.place());
    let key = if has_key { format!("Authorization: Bearer {key}\r\n") } else { String::new() };
    Ok((to, format!("{what} {}{path} HTTP/1.1\r\nHost: {}\r\n{key}User-Agent: flyback\r\nConnection: close\r\n{more}", url.path, url.place()).into_bytes()))
}

/// A search of one's own that isn't SearXNG: it gets `{"query": "..."}`.
const OWN: &str = "/api/search";

async fn lead_search(ctx: &Ctx, typed: &str) -> Res<String> {
    let to = if typed == "off" { String::new() } else {
        let url = Url::parse(typed).map_err(|why| format!("ask setup: {typed}: {why}"))?;
        if url.secure {
            return Err("ask setup: only http for now, to a computer at home".into());
        }
        let path = url.path.split('?').next().unwrap_or_default().trim_end_matches('/');
        format!("http://{}{path}{}", url.place(), if path.ends_with("/search") { "" } else { "/search" })
    };
    if !to.is_empty() {
        resolve(ctx, &to).await.map_err(|why| format!("ask setup: {why}"))?;
    }
    let (search, place) = (to.clone(), place(&to));
    ctx.now(move |w| {
        let stan = &mut w.door().stan;
        (stan.search, stan.changed) = (search.clone(), true);
    }).await;
    Ok(if to.is_empty() { "Stan doesn't search the web any more".into() } else { format!("Stan searches the web at {place} from now on. ask setup search off ends that") })
}

async fn lead(ctx: &Ctx, to: &str) -> Res<String> {
    resolve(ctx, to).await.map_err(|why| format!("ask setup: {why}"))?;
    let (address, place) = (String::from(to), place(to));
    let has_key = ctx.now(move |w| {
        let stan = &mut w.door().stan;
        stan.lead_to(address.clone());
        !stan.key.is_empty()
    }).await;
    Ok(format!("Stan asks {place} from now on. {}", if has_key { "The key stays" } else { "ask setup key takes a key, if it wants one" }))
}

async fn keep_model(ctx: &Ctx, name: String) {
    ctx.now(move |w| {
        let stan = &mut w.door().stan;
        (stan.model, stan.changed) = (name.clone(), true);
    }).await;
}

async fn keep_key(ctx: &Ctx, key: String) {
    ctx.now(move |w| {
        let stan = &mut w.door().stan;
        (stan.key, stan.changed) = (key.clone(), true);
    }).await;
}

async fn models(ctx: &Ctx) -> Res<Vec<String>> {
    let mut all = here::run(ctx, COMMAND, [('l', String::new())].into(), Vec::new(), None).await?;
    let mut names: Vec<String> = Vec::new();
    while let Some(some) = all.next().await? {
        names.extend(text::decode(&some.bytes()).lines().filter(|n| is_model(n)).map(String::from));
    }
    Ok(names)
}

/// One of those that the server has. Without somebody to ask they are only told.
async fn choose(ctx: &Ctx) -> Res<String> {
    let names = models(ctx).await?;
    let chosen = match &names[..] {
        [] => return Err("ask setup: it doesn't say which models it has. ask setup model NAME sets one".into()),
        [one] => one.clone(),
        _ if !is_seen(ctx) || ctx.sure => return Ok(names.join("\n")),
        _ => {
            let mut buttons: Vec<&str> = names.iter().take(BUTTONS).map(String::as_str).collect();
            buttons.push("Whichever is first");
            let more = if names.len() > BUTTONS { format!(" It has {} more: ask setup model NAME takes any.", names.len() - BUTTONS) } else { String::new() };
            let at = ctx.ask(format!("Which model?{more}"), &buttons).await;
            if at + 1 == buttons.len() { String::new() } else { names[at].clone() }
        }
    };
    let said = if chosen.is_empty() { "The model is whichever it has first".into() } else { format!("The model is {chosen}") };
    keep_model(ctx, chosen).await;
    Ok(said)
}

const BAD_KEY: &str = "ask setup: that is no key: it is one word of letters, digits and signs. The one before stays";

fn as_key(line: &str) -> Res<String> {
    let key = line.trim();
    if is_key(key) { Ok(key.into()) } else { Err(BAD_KEY.into()) }
}

/// Hidden, also if it is pasted. Lines with nothing in them come along then, and aren't the answer. `may_be_none`: unless nothing follows.
async fn typed_key(ctx: &Ctx, address: &str, may_be_none: bool) -> Res<Option<String>> {
    let none = if may_be_none { " Enter alone: it wants none, or the one that is kept" } else { "" };
    ctx.out(Out::Lines([text::line(Ink::Normal, format!("The key for {}, typed or pasted, then Enter. It isn't shown.{none}", place(address)))].into()));
    let mut line = ctx.ask_secret().await;
    while line.trim().is_empty() {
        line = if may_be_none {
            let until = ctx.port.borrow().now + PASTED_US;
            ctx.port.borrow_mut().secret = true;
            let more = ctx.ask_until(until).await;
            ctx.port.borrow_mut().secret = false;
            let Some(more) = more else { return Ok(None) };
            more
        } else {
            ctx.ask_secret().await
        };
    }
    as_key(&line).map(Some)
}

/// `cat key | ask setup key`. An empty one takes the old one away.
async fn piped(mut input: Input) -> Res<String> {
    let mut all = Vec::new();
    while let Some(some) = input.next().await? {
        all.extend(some.bytes());
        if all.len() > MOST_PIPED {
            return Err(BAD_KEY.into());
        }
    }
    only_line(&all)
}

fn only_line(all: &[u8]) -> Res<String> {
    let text = text::decode(all);
    let mut lines = text.split(['\n', '\r']).map(str::trim).filter(|l| !l.is_empty());
    match (lines.next(), lines.next()) {
        (None, _) => Ok(String::new()),
        (Some(one), None) => as_key(one),
        _ => Err(BAD_KEY.into()),
    }
}

/// `ssh ADDRESS 'ask setup key' < file`
async fn from_elsewhere(ctx: &Ctx) -> Res<String> {
    let until = ctx.port.borrow().now + PIPED_US;
    loop {
        {
            let port = ctx.port.borrow();
            let Piped { bytes, over } = &port.piped;
            let is_whole = || bytes.iter().position(|b| matches!(b, b'\n' | b'\r')).is_some_and(|at| !bytes[..at].trim_ascii().is_empty());
            if *over || is_whole() || bytes.len() > MOST_PIPED {
                let key = only_line(bytes)?;
                // Whoever forgot the file doesn't mean that the key is to go.
                return if key.is_empty() { Err("ask setup: no key came. ssh ADDRESS 'ask setup key' < FILE sends the one in a file".into()) } else { Ok(key) };
            }
            if port.now > until {
                return Err("ask setup: no key came. ssh ADDRESS 'ask setup key' < FILE sends the one in a file".into());
            }
        }
        pause().await;
    }
}

/// The last line before this one that wasn't for him, what it said, and where that was.
pub fn last(t: &Transcript) -> Option<(String, String, String)> {
    let block = t.blocks.iter().rev().find(|b| b.typed.as_ref().is_some_and(|l| !is_his(l)))?;
    let mut said = String::new();
    for part in &block.parts {
        match part {
            Part::Text(lines) => lines.iter().map(text::flat).filter(|l| l != HINT).for_each(|l| said += &(l + "\n")),
            Part::Items(items) => items.iter().take(200).for_each(|i| said += &format!("{}\n", i.name)),
            _ => (),
        }
    }
    let from = said.ceil_char_boundary(said.len().saturating_sub(SAID));
    Some((block.typed.clone()?, said[from..].into(), block.folder.clone()))
}

impl Shell {
    /// What came for the line of `exec`, and whether that was all.
    pub fn exec_input(&mut self, bytes: &[u8], over: bool) {
        let piped = &mut self.port.borrow_mut().piped;
        let room = (MOST_PIPED + 1).saturating_sub(piped.bytes.len());
        piped.bytes.extend(&bytes[..bytes.len().min(room)]);
        piped.over |= over;
    }

    /// The commands that he offered stand in the line one after the other: the next one once the one before went well.
    pub(crate) fn offers_next(&mut self, went_well: bool) {
        let (new, runs) = {
            let mut port = self.port.borrow_mut();
            (core::mem::take(&mut port.offers), core::mem::take(&mut port.runs))
        };
        if !new.is_empty() {
            self.offered = new.into();
        } else if !core::mem::take(&mut self.ran_offered) {
            return;
        } else if !went_well {
            self.offered.clear();
        }
        if self.editor.is_empty() && let Some(line) = self.offered.pop_front() {
            self.offering = line.split(' ').next().map(String::from);
            if runs && went_well { self.submit(line, None, false) } else { self.editor.show(&line) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_as_it_is_typed() {
        for (line, is) in [
            ("ask what's on the card?", Some("ask \"what's on the card?\"")), ("ASK  a * b; c", Some("ask \"a * b; c\"")), ("ask why does it hum", Some("ask \"why does it hum\"")), ("ask \"a b\" > x", None), ("ask why", None), ("ask why | less", None),
            ("ask new", None), ("ask new; ps", None), ("ask new;ps", None), ("ask on && ls", None), ("ask why|less", None), ("ask games; and music", Some("ask \"games; and music\"")), ("ask", None), ("ask setup", None), ("ask setup key", None), ("ask setup address nas:8000", None), ("ask setup of the sound", Some("ask \"setup of the sound\"")), ("ask -h", None), ("asks me", None), ("echo ask me", None), ("ask df", Some("ask df")),
        ] {
            assert_eq!(as_typed(line).as_deref(), is, "{line}");
        }
    }

    #[test]
    fn how_much_is_free() {
        for (line, is) in [("0.9G free of 0.9G   /", Some(100)), ("1859G free of 1861G /usb/T7", Some(99)), ("about 512M free of 1.0G", Some(50)), ("0 free of 64G /", Some(0)), ("900 free of 1.9k", Some(46)), ("3 free of 0", None), ("free of charge", None), ("x free of y", None), ("99999999999999999999G free of 1G", None)] {
            assert_eq!(share(line), is, "{line}");
        }
    }

    #[test]
    fn addresses() {
        for (typed, is) in [
            ("192.168.1.20:8000", "http://192.168.1.20:8000/v1"), ("http://nas/", "http://nas/v1"), ("http://nas:11434/v1/", "http://nas:11434/v1"), ("http://nas/llm/v1/chat/completions", "http://nas/llm/v1"), ("nas/v1/models?x", "http://nas/v1"),
        ] {
            assert_eq!(whole(typed).as_deref(), Ok(is), "{typed}");
        }
        assert!(whole("https://nas").is_err_and(|w| w.contains("only http")) && whole("a b").is_err() && whole("").is_err());
    }

    #[test]
    fn a_key_out_of_a_file() {
        for (file, is) in [("abc\n", Some("abc")), ("  abc  \r\n\n", Some("abc")), ("abc", Some("abc")), ("", Some("")), ("\n", Some("")), ("a b\n", None), ("a\nb\n", None), ("ä", None)] {
            assert_eq!(only_line(file.as_bytes()).ok().as_deref(), is, "{file:?}");
        }
    }
}
