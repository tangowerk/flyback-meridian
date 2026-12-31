//! `run zork1.z3`: a text adventure on the whole screen, and what belongs to it on the card.
//!
//! It runs here and not as a guest: it is text, so it has the shell's screen, keyboard and terminal elsewhere without any of them being made a second
//! time, and it may go on beside a frozen game. `crates/story` does a small piece in every turn, and believes nothing of the file.
//!
//! In `/saves/STORY` each story has a folder: the states by the names that somebody gave them, and one that is kept by itself.

use crate::{
    call::{self, Call, Did},
    path,
    safe::Writer,
    text,
    work::{Ctx, Found, Out, Res, idle, pause, says},
};
use alloc::{format, string::{String, ToString}, sync::Arc, vec, vec::Vec};
use luneo_beam_home::{Entry, Ink, Kind};
use luneo_beam_story::{Fault, Key, LARGEST, Player, THEMES, Want, story_of};
use luneo_beam_systems::System;
use luneo_beam_tty::{Key as Pressed, MouseAct};

pub(crate) const FOLDER: &str = "/saves/STORY";
const COLOURS: &str = "/saves/STORY/colours.txt";
/// The state that is kept by itself, and the ending of the others.
const LAST: &str = "last.auto";
const ENDING: &str = ".qzl";
/// Instructions in one turn: well below a millisecond.
const FUEL: u32 = 1500;
/// Pictures of the screen, at most so often.
const FRAME: u64 = 1_000_000 / 30;
/// Nobody has typed for so long: a good moment to keep where the story is.
const IDLE: u64 = 4_000_000;
const PIECE: usize = 16 << 10;
/// No state is larger.
const LARGEST_STATE: u64 = 1 << 20;

/// Whether this file is for us. A .dat may be anything: what is in it is looked at later.
pub fn is_one(found: &Found) -> bool {
    let is_dat = luneo_beam_systems::has_ending(&found.path, "dat");
    matches!(found.entry.kind, Kind::Game | Kind::File) && (is_dat || System::of_path(&found.path).is_some_and(System::is_text))
}

pub async fn play(ctx: &Ctx, found: &Found) -> Res<()> {
    let name = path::name(&found.path);
    let fault = |f: Fault| format!("{name}: {f}");
    call::needs_person(ctx, "run")?;
    if found.entry.size > LARGEST as u64 {
        return Err(fault(Fault::TooLarge));
    }
    let file = whole(ctx, &found.path, found.entry.size).await?;
    if luneo_beam_systems::has_ending(name, "dat") && story_of(&file).is_none() {
        return Err(format!("{name}: isn't a game, a song, a picture or a state"));
    }
    let said = whole(ctx, COLOURS, 100).await.unwrap_or_default();
    let said = text::decode(&said);
    let theme = THEMES.iter().position(|t| t.name == said.trim()).unwrap_or(0);
    let (columns, rows) = size(ctx);
    let player = Player::new(file, columns, rows, ctx.port.borrow().now as u32, theme).map_err(fault)?;
    let title = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let folder = place(ctx, title, &player.identity()).await?;
    let mut table = Table { ctx: ctx.clone(), player, folder, note: String::new(), drawn: 0, used: 0, themed: false, trouble: None };
    table.begin().await;
    table.ctx.port.borrow_mut().call = Some(Call::of_story());
    let ended = table.talk().await;
    // The state first: whoever ends the shell now has it.
    table.keep(ended.is_some()).await;
    table.say(String::new());
    table.draw(false);
    ctx.port.borrow_mut().call = None;
    match (ended.flatten(), table.trouble) {
        (Some(f), _) => Err(fault(f)),
        (None, Some(why)) => Err(why),
        (None, None) => Ok(()),
    }
}

/// Of the screen it is played on, without the line below.
fn size(ctx: &Ctx) -> (usize, usize) {
    let port = ctx.port.borrow();
    match port.terminal {
        Some((columns, rows)) => (columns.clamp(20, 80), rows.saturating_sub(1).clamp(5, 25)),
        // As many as the shell has: what is nearer to the edge than those isn't seen on a TV set.
        None => (port.screen.clamp(32, 80), 25),
    }
}

/// So much of a file, or all of it.
async fn whole(ctx: &Ctx, path: &str, size: u64) -> Res<Vec<u8>> {
    let mut data = Vec::new();
    while (data.len() as u64) < size {
        let some = PIECE.min(size as usize - data.len());
        let piece = ctx.read(path, data.len() as u64, some).await?;
        if piece.is_empty() {
            break;
        }
        data.extend(piece);
    }
    Ok(data)
}

/// The folder of a story: by its release, date and sum, whatever the file is called now.
async fn place(ctx: &Ctx, title: &str, identity: &str) -> Res<String> {
    let known = match ctx.look(FOLDER).await? {
        Some(_) => ctx.list(FOLDER).await?.into_iter().find(|e| e.kind == Kind::Folder && e.name.ends_with(identity)).map(|e| e.name),
        None => None,
    };
    Ok(path::join(FOLDER, &known.unwrap_or_else(|| format!("{} {identity}", title.chars().take(60).collect::<String>().trim()))))
}

struct Table {
    ctx: Ctx,
    player: Player,
    folder: String,
    /// What the line below says until the next key.
    note: String,
    drawn: u64,
    /// When somebody typed last.
    used: u64,
    /// Other colours were chosen.
    themed: bool,
    /// Why the last state couldn't be kept.
    trouble: Option<String>,
}

impl Table {
    fn now(&self) -> u64 {
        self.ctx.port.borrow().now
    }

    /// Goes on where somebody stopped, and finds what they have saved.
    async fn begin(&mut self) {
        let Ok(Some(_)) = self.ctx.look(&self.folder).await else { return };
        let mut all: Vec<Entry> = self.ctx.list(&self.folder).await.unwrap_or_default();
        all.sort_by_key(|e| core::cmp::Reverse(e.time));
        self.player.set_names(all.iter().filter_map(|e| Some(e.name.strip_suffix(ENDING)?.to_string())).collect());
        let Some(last) = all.iter().find(|e| e.name == LAST) else { return };
        let state = self.load(LAST, last.size).await;
        self.note = match state {
            Ok(state) if self.player.go_on(&state) => "Goes on where you stopped. To begin: restart".into(),
            _ => "The last state can't be read".into(),
        };
    }

    async fn load(&self, name: &str, size: u64) -> Res<Vec<u8>> {
        if size > LARGEST_STATE {
            return Err("it is damaged".into());
        }
        whole(&self.ctx, &path::join(&self.folder, name), size).await
    }

    async fn store(&self, to: &str, data: Vec<u8>) -> Res<()> {
        for folder in ["/saves", FOLDER, &self.folder] {
            if self.ctx.look(folder).await?.is_none() {
                self.ctx.make_folder(folder).await.map_err(|f| says(folder, &f))?;
            }
        }
        let over = self.ctx.look(to).await?.is_some();
        let mut writer = Writer::on(&self.ctx, to, over).await;
        let mut done = writer.write(data).await;
        if done.is_ok() {
            done = writer.finish().await;
        }
        if done.is_err() {
            writer.give_up().await;
        }
        done.map_err(|f| says(to, &f))
    }

    /// Writes down where the story is, if there is something new.
    async fn keep(&mut self, ended: bool) {
        if core::mem::take(&mut self.themed) {
            // Only a wish: the story matters more.
            let _ = self.store(COLOURS, format!("{}\n", self.player.theme().name).into_bytes()).await;
        }
        if !self.player.is_fresh() && !ended {
            return;
        }
        if let Some(state) = self.player.keep(ended) {
            self.trouble = self.store(&path::join(&self.folder, LAST), state).await.err();
            if let Some(why) = &self.trouble {
                self.say(format!("Not kept: {why}"));
            }
        }
    }

    /// In the line below.
    fn say(&mut self, words: String) {
        self.note = words;
        self.player.redraw();
    }

    /// If anything has changed. The last picture stays among the answers.
    fn draw(&mut self, open: bool) {
        let Some(mut cells) = self.player.look() else { return };
        self.drawn = self.now();
        let words = match (&self.note, cells.columns < 60) {
            (note, _) if !note.is_empty() => note.clone(),
            (_, true) => "Esc leaves  F9 colours  PgUp back".into(),
            _ => "Esc leaves, and next time it goes on here  F9 colours  PgUp looks back".into(),
        };
        (cells.open, cells.status) = (open, vec![text::line(Ink::Dim, words)]);
        self.ctx.out(Out::Cells(Arc::new(cells)));
    }

    /// What was pressed next. The outer `None`: somebody leaves.
    fn next(&self) -> Option<Option<Did>> {
        let mut port = self.ctx.port.borrow_mut();
        let call = port.call.as_mut()?;
        (!call.takes_menu()).then(|| call.next())
    }

    /// Until somebody leaves (`None`), or the story ends.
    async fn talk(&mut self) -> Option<Option<Fault>> {
        self.used = self.now();
        loop {
            let (columns, rows) = size(&self.ctx);
            self.player.resize(columns, rows);
            while let Some(did) = self.next()? {
                self.used = self.now();
                let key = match did {
                    Did::Key(Pressed::Char('c'), held) if held.ctrl => return None,
                    Did::Key(Pressed::Escape, _) if !self.player.is_naming() => return None,
                    Did::Key(Pressed::F(9), _) => {
                        self.note = format!("Colours: {}", self.player.next_theme().name);
                        self.themed = true;
                        continue;
                    }
                    Did::Key(key, held) if !held.ctrl && !held.alt => key_of(key),
                    Did::Mouse(mouse) => {
                        if let MouseAct::Wheel { up } = mouse.act {
                            self.player.wheel(up);
                        }
                        None
                    }
                    Did::Key(..) => None,
                };
                if let Some(key) = key {
                    self.note.clear();
                    if let Some(want) = self.player.key(key) {
                        self.wants(want).await;
                    }
                }
            }
            if let Some(want) = self.player.turn(self.now(), FUEL)
                && let Some(ended) = self.wants(want).await
            {
                return Some(ended);
            }
            // The sounds of a story are only bleeps.
            let bells = self.player.bleeps();
            self.ctx.port.borrow_mut().bells.extend(bells);
            if self.now() >= self.drawn + FRAME {
                self.draw(true);
            }
            if self.player.is_fresh() && self.player.is_waiting() && self.now() > self.used + IDLE {
                self.keep(false).await;
            }
            if self.player.is_waiting() { idle().await } else { pause().await }
        }
    }

    async fn wants(&mut self, want: Want) -> Option<Option<Fault>> {
        match want {
            Want::Store { name, state } => {
                let done = self.store(&path::join(&self.folder, &format!("{name}{ENDING}")), state).await;
                self.player.stored(&name, done);
            }
            Want::Fetch { name } => {
                let file = format!("{name}{ENDING}");
                let found = self.ctx.look(&path::join(&self.folder, &file)).await;
                let state = match found {
                    Ok(Some(f)) => self.load(&file, f.entry.size).await,
                    Ok(None) => Err(format!("there is no {name}")),
                    Err(why) => Err(why),
                };
                self.player.fetched(state);
            }
            Want::Over(why) => return Some(why),
        }
        None
    }
}

fn key_of(key: Pressed) -> Option<Key> {
    Some(match key {
        Pressed::Char(c) => Key::Char(c),
        Pressed::Enter => Key::Enter,
        Pressed::Escape => Key::Escape,
        Pressed::Backspace => Key::Backspace,
        Pressed::Delete => Key::Delete,
        Pressed::Left => Key::Left,
        Pressed::Right => Key::Right,
        Pressed::Up => Key::Up,
        Pressed::Down => Key::Down,
        Pressed::Home => Key::Home,
        Pressed::End => Key::End,
        Pressed::PageUp => Key::PageUp,
        Pressed::PageDown => Key::PageDown,
        Pressed::F(n) => Key::F(n),
        _ => return None,
    })
}
