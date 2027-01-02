//! Stan at the screen and the keys of this device: `screen` says what is to be seen, `press` does what a person would do with their hands. Both run in `commands.app`; what
//! comes of it goes over the shell (`passes`), and there counts whether somebody has given him the keys. Past that `flyback_remote` looks once more where they go.

use crate::{
    commands::say_all,
    hands::{Board, How, Script, button},
    parse::Word,
    png::{base64, png},
    sight::{self, Row},
    streams::Input,
    table::{Flags, how_to},
    work::{Ctx, Res, idle},
};
use alloc::{format, string::{String, ToString}, vec::Vec};
use core::cell::Cell;
use flyback_control::{Answer, Ask, LONGEST, Scene, State, Step, take, unpack};
use flyback_home::Layout;

/// Steps of a task with the keys, each a line.
pub const STEPS: usize = 40;
const LASTS_US: u64 = 300_000_000;
/// For one line: longer than anything that may be asked.
const PATIENCE_US: u64 = 90_000_000;
const SECOND_US: u64 = 1_000_000;

/// The keys are his, until then.
#[derive(Debug)]
pub struct Grant {
    until: u64,
    left: Cell<usize>,
    /// The task is done. He may still say so, though something else is in front.
    pub is_over: Cell<bool>,
}

impl Grant {
    pub fn from(now: u64) -> Self {
        Self { until: now + LASTS_US, left: Cell::new(STEPS * 4), is_over: Cell::new(false) }
    }

    pub fn is_left(&self, now: u64) -> bool {
        now < self.until && !self.is_over.get()
    }
}

/// The shell's side. `acts`: the command may do so at all.
pub async fn passes(ctx: &Ctx, acts: bool, message: Vec<u8>) -> Res<Vec<u8>> {
    let nonsense = || "that makes no sense".to_string();
    let ask = take(&mut message.clone(), LONGEST).ok().flatten().and_then(|m| Ask::read(&m)).ok_or_else(nonsense)?;
    let now = ctx.port.borrow().now;
    match ask {
        Ask::State | Ask::Wait { .. } => (),
        Ask::Picture => {
            // A game has the whole picture.
            let is_hidden = ctx.now(|w| w.guest().is_some_and(|g| !g.frozen)).await;
            if !is_hidden && (ctx.port.borrow().shows_key || ctx.port.borrow().reads_key) {
                return Err("a key or a password may be on the screen. clear takes it away, and then you can look".into());
            }
            let port = &mut *ctx.port.borrow_mut();
            (port.foreign, port.saw) = (true, true);
        }
        Ask::Act(_) if ctx.guard.as_ref().is_some_and(|g| g.has_key()) => return Err(crate::guard::WAS_KEY.into()),
        Ask::Act(_) if acts => {
            let grant = ctx.port.borrow().steers.upgrade().filter(|_| ctx.port.borrow().scripts.is_empty());
            let grant = grant.ok_or("only Stan presses keys, in a line of its own, for something that somebody has allowed")?;
            if !grant.is_left(now) || grant.left.get() == 0 {
                return Err("the time with the keys is over. The person has to ask once more".into());
            }
            grant.left.set(grant.left.get() - 1);
        }
        // For these there are go and disk.
        _ => return Err(nonsense()),
    }
    let mut message = Some(message);
    ctx.now(move |w| {
        let steer = &mut w.door().steer;
        (steer.asks, steer.answer) = (message.take(), None);
    }).await;
    while ctx.port.borrow().now < now + PATIENCE_US {
        if let Some(answer) = ctx.now(|w| w.door().steer.answer.take()).await {
            return Ok(answer);
        }
        idle().await;
    }
    Err("the screen doesn't answer".into())
}

/// From here on in the program outside.
async fn put(ctx: &Ctx, ask: Ask) -> Res<Answer> {
    let said = ctx.world({
        let message = ask.write();
        move |w| w.steer(&message)
    }).await.map_err(|why| why.to_string())?;
    let message = take(&mut said.clone(), usize::MAX).ok().flatten().and_then(|m| Answer::read(&m));
    match message.ok_or("the screen says something that makes no sense")? {
        Answer::No(why) => Err(why),
        Answer::Paused(..) => Err("a person has pressed a key: they have them again".into()),
        answer => Ok(answer),
    }
}

async fn state(ctx: &Ctx) -> Res<State> {
    match put(ctx, Ask::State).await? {
        Answer::State(state) => Ok(state),
        _ => Err("the screen says something else".into()),
    }
}

/// A page is on the screen after so many milliseconds without a change.
const DRAWN: u32 = 200;
/// Changes in so many fields of the picture don't count: a cursor that blinks.
const SPARE: u8 = 4;

/// Until the picture stands still.
async fn rests(ctx: &Ctx, still: u32, most: u32) -> Res<()> {
    put(ctx, Ask::Wait { still: Some(still), most, spare: SPARE }).await.map(drop)
}

pub struct Seen {
    pub words: Vec<String>,
    /// A PNG in base64, if the words don't say it all.
    pub picture: Option<String>,
}

/// What is on the screen, and the lines that can be read there.
struct Sight {
    now: State,
    pixels: Vec<u32>,
    width: usize,
    rows: Vec<Row>,
}

async fn looks(ctx: &Ctx) -> Res<Sight> {
    let now = state(ctx).await?;
    if now.menu {
        // A page that has just opened or changed is still being drawn: until then the picture is the one before it.
        rests(ctx, DRAWN, 1500).await?;
    }
    let Answer::Picture(width, height, data) = put(ctx, Ask::Picture).await? else { return Err("the screen says something else".into()) };
    let width = width as usize;
    let pixels = unpack(&data, width * height as usize).filter(|p| !p.is_empty()).ok_or("the picture is damaged")?;
    let rows = sight::read(&pixels, width).await;
    Ok(Sight { now, pixels, width, rows })
}

/// Bytes of it. More a small model has no room for.
const LARGE: usize = 600 << 10;

/// What is to be seen, in words, and what isn't.
pub async fn sees(ctx: &Ctx) -> Res<Seen> {
    looks(ctx).await.map(says)
}

fn says(seen: Sight) -> Seen {
    let Sight { now, pixels, width, rows } = seen;
    let front = now.games.iter().find(|g| g.front);
    let name = front.map_or("a program", |g| g.title.as_str());
    let mut lines = Vec::from([match now.scene {
        _ if now.menu => "In front: a page of the menu".to_string(),
        Scene::Start => "In front: the start screen".into(),
        Scene::Shell => "In front: the shell. No menu is open: the line at the top with Flyback, File, Edit is always there".into(),
        Scene::Game => format!("In front: {name} ({})", now.system.trim_start_matches('/')),
        Scene::Sender => "In front: the picture of a PC".into(),
    }]);
    if now.scene != Scene::Game && let Some(front) = front {
        lines.push(format!("Behind it, standing still: {} ({}). go brings it back", front.title, now.system.trim_start_matches('/')));
    }
    for (i, disk) in now.drives.iter().enumerate() {
        let drive = if now.drives.len() > 1 { format!("drive {}", i + 1) } else { "the drive".into() };
        lines.push(disk.map_or_else(|| format!("In {drive}: nothing"), |disk| format!("In {drive}: disk {} of {}", disk as u32 + 1, now.disks)));
    }
    if rows.is_empty() {
        lines.push("No words can be read in the picture. It may show anything: only the person sees it".into());
    } else {
        lines.push(if now.scene == Scene::Game && !now.menu { "Words in the picture (of the rest only the person knows; > is on another ground, mostly what is chosen):" } else { "Words in the picture (> is on another ground, mostly what is chosen):" }.into());
        lines.extend(sight::told(&rows).lines().map(String::from));
    }
    let is_painted = now.scene != Scene::Shell && !now.menu || rows.is_empty();
    let picture = is_painted.then(|| base64(&png(&pixels, width, (1, 1)))).filter(|p| p.len() < LARGE);
    Seen { words: lines, picture }
}

/// `screen [-w seconds]`
pub async fn screen(ctx: &Ctx, flags: &Flags, words: Vec<Word>) -> Res<Input> {
    if !words.is_empty() {
        return ctx.misused(format!("screen: {}", how_to("screen")));
    }
    if let Some((_, most)) = flags.iter().rfind(|f| f.0 == 'w') {
        let most = most.parse::<u32>().ok().filter(|n| (1..=60).contains(n)).ok_or("screen: -w takes 1 to 60 seconds")?;
        rests(ctx, 1000, most * 1000).await.map_err(|why| format!("screen: {why}"))?;
    }
    sees(ctx).await.map(|seen| say_all(seen.words)).map_err(|why| format!("screen: {why}"))
}

/// Milliseconds that a key is held, and until the next one: some pictures of a machine, so that its system sees it.
const TAP: (u16, u16) = (80, 60);
const TYPED: u16 = 40;
/// A button of a controller.
const PLAYED: u16 = 150;
/// Steps of the mouse in 20 ms.
const SPEED: u32 = 6;

/// `press key ...`, `press -t text`, `press -p button ...`, `press -m right,down [click]`
pub async fn press(ctx: &Ctx, flags: &Flags, words: Vec<Word>) -> Res<Input> {
    let has = |flag| flags.iter().any(|f| f.0 == flag);
    let words: Vec<String> = words.into_iter().map(|w| w.text).collect();
    if words.is_empty() && !has('m') {
        return ctx.misused(format!("press: {}", how_to("press")));
    }
    done(ctx, flags, &words).await.map(say_all).map_err(|why| format!("press: {why}"))
}

/// Presses on the way to an entry of the menu, and looks.
const ROUNDS: usize = 20;
/// Values that are tried.
const VALUES: usize = 24;
/// At once, before he looks again.
const FAR: usize = 15;

/// What stands left in a line of the menu, and what it is set to.
fn parts(row: &Row) -> (&str, &str) {
    row.text.split_once("  ").unwrap_or((&row.text, ""))
}

fn is_same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The entry that is called so, or the only one that begins so. The title may have the same name, and stands above.
fn entry(rows: &[Row], name: &str) -> Option<usize> {
    let begins = |row: &Row| name.chars().count() > 2 && parts(row).0.to_lowercase().starts_with(&name.trim().to_lowercase());
    rows.iter().rposition(|r| is_same(parts(r).0, name)).or_else(|| {
        let mut all = (0..rows.len()).filter(|i| begins(&rows[*i]));
        all.next().filter(|_| all.next().is_none())
    })
}

/// Below the entries the buttons of a controller stand on grounds of their own.
fn mark(rows: &[Row]) -> Option<usize> {
    rows.iter().position(|r| r.marked)
}

fn number(text: &str) -> Option<i32> {
    text.trim().trim_end_matches('%').trim_end().parse().ok()
}

/// A key of the menu, some times, and what is there then.
async fn taps(ctx: &Ctx, key: &str, times: usize, before: &[Row]) -> Res<Sight> {
    let script = Script::press(&alloc::vec![key.to_string(); times], Board::Of(Layout::Us), How::Tap(TAP.0, TAP.1))?;
    for part in script.parts() {
        put(ctx, Ask::Act(part.to_vec())).await?;
    }
    // It may take a moment more.
    for is_last in [false, true] {
        let seen = looks(ctx).await?;
        if !seen.now.menu {
            break;
        }
        if is_last || seen.rows != before {
            return Ok(seen);
        }
    }
    Err("the page of the menu is gone".into())
}

/// On a page of the menu nobody types. The mark goes to the entry of this name, or the one that is marked gets this value: with nothing but arrows, and if it has no such value
/// it keeps the one it had.
async fn chooses(ctx: &Ctx, name: &str) -> Res<(String, Sight)> {
    let mut seen = looks(ctx).await?;
    if entry(&seen.rows, name).is_some() {
        for round in 0..ROUNDS {
            let Some(at) = entry(&seen.rows, name) else { break };
            let (key, far) = match mark(&seen.rows) {
                Some(now) if now == at => return Ok((format!("The mark is on: {}", seen.rows[at].text), seen)),
                Some(now) => (if now > at { "up" } else { "down" }, now.abs_diff(at)),
                None => ("down", 1),
            };
            // Lines that are no entries may stand between them.
            seen = taps(ctx, key, if round == 0 { far.min(FAR) } else { 1 }, &seen.rows).await?;
        }
        return Err(format!("the mark doesn't get to {name}"));
    }
    let entries = seen.rows.iter().filter(|r| !r.marked || parts(r).0.chars().count() > 1).map(|r| parts(r).0).collect::<Vec<_>>().join(", ");
    let value = |rows: &[Row]| mark(rows).map(|i| parts(&rows[i])).filter(|p| !p.1.is_empty()).map(|(of, value)| (of.to_string(), value.to_string()));
    let Some((of, first)) = value(&seen.rows) else { return Err(format!("nothing here is called {name}. On this page: {entries}")) };
    let fits = |value: &str| is_same(value, name) || number(name).is_some_and(|n| number(value) == Some(n));
    if fits(&first) {
        return Ok((format!("{of} is {first} already"), seen));
    }
    // The volume would go all the way up for a word that it never has.
    if number(name).is_some() != number(&first).is_some() {
        return Err(format!("nothing here is called {name}, and {of} has {first}. On this page: {entries}"));
    }
    let (on, back) = if number(name).zip(number(&first)).is_some_and(|(to, from)| to < from) { ("left", "right") } else { ("right", "left") };
    let mut tried = Vec::from([first]);
    while tried.len() < VALUES {
        seen = taps(ctx, on, 1, &seen.rows).await?;
        match value(&seen.rows).filter(|v| v.0 == of) {
            Some((_, new)) if fits(&new) => return Ok((format!("{of} is {new} now"), seen)),
            // Once around, or at the end.
            Some((_, new)) if tried.contains(&new) => {
                if new == tried[0] {
                    return Err(format!("{of} has no {name}, only: {}. And nothing else here is called so: {entries}", tried.join(", ")));
                }
                break;
            }
            Some((_, new)) => tried.push(new),
            None => break,
        }
    }
    if tried.len() > 1 {
        taps(ctx, back, tried.len() - 1, &seen.rows).await?;
    }
    Err(format!("{of} has no {name}, only: {}. And nothing else here is called so: {entries}", tried.join(", ")))
}

async fn done(ctx: &Ctx, flags: &Flags, words: &[String]) -> Res<Vec<String>> {
    let value = |flag| flags.iter().rfind(|f| f.0 == flag).map(|f| f.1.as_str());
    let held = match value('d') {
        None => None,
        Some(typed) => Some(typed.parse::<u16>().ok().filter(|n| (1..=10).contains(n)).ok_or("-d takes 1 to 10 seconds")? * 1000),
    };
    let now = in_front(ctx).await?;
    let is_game = now.scene == Scene::Game && !now.menu;
    let board = match now.system.as_str() {
        "/c64" if is_game => Board::C64,
        // An app has the person's own keyboard.
        _ if is_game && now.system.len() > 1 && flyback_systems::System::every().any(|s| !s.about().app && now.system[1..] == *s.folder()) => Board::Of(Layout::Us),
        _ => Board::Of(Layout::of(now.keyboard)),
    };
    let is_plain = value('p').or(value('2')).or(value('m')).is_none();
    let script = if value('p').is_some() || value('2').is_some() {
        let player = value('2').is_some() as u8;
        let mut script = Script::default();
        for word in words {
            let mut all = 0;
            for name in word.split('+') {
                all |= button(name).ok_or_else(|| format!("a controller has no button {name}: up, down, left, right, fire, a, b, x, y, l, r, start, select"))?.0;
            }
            script.steps.extend([Step::Pad(player, all), Step::Rest(held.unwrap_or(PLAYED)), Step::Pad(player, 0), Step::Rest(PLAYED)]);
        }
        script
    } else if let Some(way) = value('m') {
        let way = way.split_once(',').and_then(|(x, y)| Some((x.trim().parse::<i32>().ok()?, y.trim().parse::<i32>().ok()?)));
        let (x, y) = way.filter(|(x, y)| x.abs() <= 1000 && y.abs() <= 1000).ok_or("-m takes steps to the right and down, like -m 20,-5")?;
        let mut script = Script::default();
        script.way(x, y, SPEED);
        for word in words {
            let (button, times) = match word.as_str() { "click" => (0, 1), "double" => (0, 2), "right" => (1, 1), _ => return Err("behind -m stands click, double or right".into()) };
            (0..times).for_each(|_| script.steps.extend([Step::Button(button, true), Step::Rest(held.unwrap_or(TAP.0)), Step::Button(button, false), Step::Rest(TAP.1)]));
        }
        script
    } else if value('t').is_some() && !now.menu {
        Script::text(&words.join(" "), board, (TYPED, TYPED))?
    } else {
        match Script::press(words, board, How::Tap(held.unwrap_or(TAP.0), TAP.1)) {
            Ok(script) if value('t').is_none() => script,
            _ if now.menu && is_plain => {
                let (told, seen) = chooses(ctx, &words.join(" ")).await?;
                return Ok(core::iter::once(told).chain(says(seen).words).collect());
            }
            other => other?,
        }
    };
    for part in script.parts() {
        put(ctx, Ask::Act(part.to_vec())).await?;
    }
    // What came of it he wants to know anyway.
    rests(ctx, 300, 2000).await?;
    sees(ctx).await.map(|seen| seen.words)
}

/// What was just started may need a moment until it is there.
async fn in_front(ctx: &Ctx) -> Res<State> {
    let end = ctx.port.borrow().now + 3 * SECOND_US;
    loop {
        let now = state(ctx).await?;
        if now.menu || now.scene == Scene::Game {
            return Ok(now);
        }
        if ctx.port.borrow().now > end {
            return Err("nothing is in front that takes keys from you: in the shell you have lines. run starts a game or an app, go brings back one that stands still, menu opens a page".into());
        }
        idle().await;
    }
}
