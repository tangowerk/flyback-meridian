//! Stan at the screen and the keys of this device: `screen` says what is to be seen, `press` does what a person would do with their hands. Both run in `commands.app`; what
//! comes of it goes over the shell (`passes`), and there counts whether somebody has given him the keys. Past that `flyback_remote` looks once more where they go.

use crate::{
    commands::say_all,
    hands::{Board, How, Script, button},
    parse::Word,
    png::{base64, png},
    sight,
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
            let port = &mut *ctx.port.borrow_mut();
            (port.foreign, port.saw) = (true, true);
        }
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

/// Bytes of it. More a small model has no room for.
const LARGE: usize = 600 << 10;

/// What is to be seen, in words, and what isn't.
pub async fn sees(ctx: &Ctx) -> Res<Seen> {
    let now = state(ctx).await?;
    let front = now.games.iter().find(|g| g.front);
    let name = front.map_or("a program", |g| g.title.as_str());
    let mut lines = Vec::from([match now.scene {
        _ if now.menu => "In front: a page of the menu".to_string(),
        Scene::Start => "In front: the start screen".into(),
        Scene::Shell => "In front: the shell".into(),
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
    let Answer::Picture(width, height, data) = put(ctx, Ask::Picture).await? else { return Err("the screen says something else".into()) };
    let width = width as usize;
    let pixels = unpack(&data, width * height as usize).filter(|p| !p.is_empty()).ok_or("the picture is damaged")?;
    let rows = sight::read(&pixels, width).await;
    if rows.is_empty() {
        lines.push("No words can be read in the picture. It may show anything: only the person sees it".into());
    } else {
        lines.push(if now.scene == Scene::Game && !now.menu { "Words in the picture (of the rest only the person knows; > is on another ground, mostly what is chosen):" } else { "Words in the picture (> is on another ground, mostly what is chosen):" }.into());
        lines.extend(sight::told(&rows).lines().map(String::from));
    }
    let is_painted = now.scene != Scene::Shell && !now.menu || rows.is_empty();
    let picture = is_painted.then(|| base64(&png(&pixels, width, (1, 1)))).filter(|p| p.len() < LARGE);
    Ok(Seen { words: lines, picture })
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

async fn done(ctx: &Ctx, flags: &Flags, words: &[String]) -> Res<Vec<String>> {
    let value = |flag| flags.iter().rfind(|f| f.0 == flag).map(|f| f.1.as_str());
    let held = match value('h') {
        None => None,
        Some(typed) => Some(typed.parse::<u16>().ok().filter(|n| (1..=10).contains(n)).ok_or("-h takes 1 to 10 seconds")? * 1000),
    };
    let now = in_front(ctx).await?;
    let is_game = now.scene == Scene::Game && !now.menu;
    let board = match now.system.as_str() {
        "/c64" if is_game => Board::C64,
        // An app has the person's own keyboard.
        _ if is_game && now.system.len() > 1 && flyback_systems::System::every().any(|s| !s.about().app && now.system[1..] == *s.folder()) => Board::Of(Layout::Us),
        _ => Board::Of(Layout::of(now.keyboard)),
    };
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
    } else if value('t').is_some() {
        Script::text(&words.join(" "), board, (TYPED, TYPED))?
    } else {
        Script::press(words, board, How::Tap(held.unwrap_or(TAP.0), TAP.1))?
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
