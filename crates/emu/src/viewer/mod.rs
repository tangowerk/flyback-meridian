//! Beam's picture viewer: the pictures of a folder, one after the other, each in the mode of the TV set that suits it best.
//!
//! | keys | pad, remote | |
//! |---|---|---|
//! | left, right; Page up, Page down, space | left, right; shoulders | the picture before, the next one |
//! | up, `+` `-` | up | nearer; then the arrows move the picture |
//! | Enter | OK (`FIRE`), `START` | slide show and its end; up and down: how long. While near: still nearer, in the end all of it again |
//! | backspace | `EAST` | one step back: from near, from the slide show, out |
//! | F | `WEST` | whole, filling the screen, 1:1 |
//! | M | `NORTH` | the mode that suits it, or one for all |
//! | I | `SELECT` | name and size |
//! | Escape | | the end |
//!
//! Of a mouse the left button is OK, the right one a step back, and the wheel goes through the folder (as keys, from the kernel).
//!
//! What is on the screen is a `Face`: a picture with a `Look`. A new one is drawn behind the one that is seen, some lines a picture, and then takes its place.

mod folder;
mod inside;
pub(crate) mod look;
mod text;

use alloc::{boxed::Box, format, string::String, sync::Arc, vec::Vec};

use luneo_beam_home::Ink;
use luneo_beam_pictures::{Axis, Canvas, Levels, Picture, blend, dim, look as look_at};

use self::folder::Folder;
use self::look::{Fit, LEVELS, Look, MODES, PHOTO, Screen};
use self::text::{Letters, Text};
use crate::state::{self, Reader};
use crate::{Error, Game, Input, Inside, Machine, Pad, Progress, System, Told, Video, Wish, nearest, sum};

const STATE: &[u8; 4] = b"LBV1";
/// What drawing may take of a picture, see `Canvas::lines`.
const DRAWING: usize = 500_000;
/// Steps of reading a file.
const STEPS: usize = 2;
/// As many as a TV set has across.
const WIDEST: usize = 768;
/// Seconds of a picture in the slide show, for up and down.
const TIMES: [u16; 9] = [2, 3, 5, 8, 12, 20, 30, 60, 120];
const LONGEST: u16 = 3600;
/// Of 32 parts, for each picture of the screen: how fast one picture becomes another.
const QUICK: u8 = 4;
const GENTLE: u8 = 1;
/// A key that is held counts again after so many pictures, and then after some more each time.
const WAIT: u16 = 24;
const AGAIN: u16 = 8;

/// Everything one can do.
mod does {
    pub const LEFT: u16 = 1;
    pub const RIGHT: u16 = 2;
    pub const UP: u16 = 4;
    pub const DOWN: u16 = 8;
    pub const OK: u16 = 16;
    pub const BACK: u16 = 32;
    pub const BEFORE: u16 = 64;
    pub const NEXT: u16 = 128;
    pub const FIT: u16 = 256;
    pub const MODE: u16 = 512;
    pub const TELL: u16 = 1024;
    pub const NEAR: u16 = 2048;
    pub const FAR: u16 = 4096;
    pub const END: u16 = 8192;

    pub const ARROWS: u16 = LEFT | RIGHT | UP | DOWN;
    pub const REPEAT: u16 = LEFT | RIGHT | BEFORE | NEXT | NEAR | FAR;
}

const PADS: [(Pad, u16); 12] = [
    (Pad::LEFT, does::LEFT), (Pad::RIGHT, does::RIGHT), (Pad::UP, does::UP), (Pad::DOWN, does::DOWN), (Pad::FIRE, does::OK), (Pad::START, does::OK), (Pad::EAST, does::BACK),
    (Pad::L, does::BEFORE), (Pad::R, does::NEXT), (Pad::WEST, does::FIT), (Pad::NORTH, does::MODE), (Pad::SELECT, does::TELL),
];
/// Plus and minus are where American and German keyboards have them, and on the keypad.
const KEYS: [(u8, u16); 20] = [
    (0x50, does::LEFT), (0x4F, does::RIGHT), (0x52, does::UP), (0x51, does::DOWN), (0x28, does::OK), (0x58, does::OK), (0x2A, does::BACK), (0x4B, does::BEFORE), (0x4E, does::NEXT),
    (0x2C, does::NEXT), (0x09, does::FIT), (0x10, does::MODE), (0x0C, does::TELL), (0x57, does::NEAR), (0x2E, does::NEAR), (0x30, does::NEAR), (0x56, does::FAR), (0x2D, does::FAR),
    (0x38, does::FAR), (0x29, does::END),
];

/// A picture as it lies on the screen.
#[derive(Clone)]
struct Face {
    name: String,
    look: Look,
    axes: (Axis, Axis),
    /// Black, if there is only something to say.
    picture: Option<Arc<Picture>>,
    canvas: Arc<Canvas>,
    /// Lines of what is seen that are drawn.
    done: usize,
}

impl Face {
    /// `what`: a picture that isn't there is black.
    fn new(name: &str, picture: Option<Arc<Picture>>, look: Look) -> Self {
        let screen = Screen::of(look.mode);
        let axes = match &picture {
            Some(p) => look::axes(p.art, (p.width, p.height), look::size(&p.head, p.art, look.mode, look.fit, look.level), &look),
            None => {
                let nothing = Axis { screen: 0, size: 0, at: 0, from: 0, smooth: false, soft: 0 };
                (nothing, nothing)
            }
        };
        Self { name: name.into(), look, axes, canvas: Arc::new(Canvas::new(screen.width, screen.height)), picture, done: 0 }
    }

    fn is_done(&self) -> bool {
        self.done >= self.axes.1.seen().len()
    }

    /// Goes on to this many lines.
    fn draw(&mut self, levels: &Levels, until: usize) {
        let ((x, y), Some(picture)) = (&self.axes, &self.picture) else { return };
        let seen = y.seen();
        let until = until.min(seen.len());
        if until > self.done {
            Arc::make_mut(&mut self.canvas).draw(levels, picture, (x, y), x.seen(), seen.start + self.done..seen.start + until);
            self.done = until;
        }
    }

    fn draw_some(&mut self, levels: &Levels) {
        let lines = Canvas::lines(&self.axes.0, &self.axes.1, DRAWING);
        self.draw(levels, self.done + lines);
    }

    /// Goes on by some pixels; only what is new at the edges has to be drawn.
    fn go(&mut self, levels: &Levels, at: (i32, i32)) {
        let Some(picture) = &self.picture else { return };
        let before = (self.axes.0.seen(), self.axes.1.seen());
        (self.axes.0.at, self.axes.1.at, self.look.at) = (at.0, at.1, at);
        let (x, y) = &self.axes;
        let (columns, lines) = (x.seen(), y.seen());
        let canvas = Arc::make_mut(&mut self.canvas);
        for some in [columns.start..before.0.start.min(columns.end), before.0.end.max(columns.start)..columns.end] {
            canvas.draw(levels, picture, (x, y), some, lines.clone());
        }
        for some in [lines.start..before.1.start.min(lines.end), before.1.end.max(lines.start)..lines.end] {
            canvas.draw(levels, picture, (x, y), columns.clone(), some);
        }
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        if self.picture.is_some() { self.canvas.line((&self.axes.0, &self.axes.1), y, out) } else { out.fill(0) }
    }
}

/// What one has set, and what a state is made of.
#[derive(Clone, Debug, PartialEq)]
struct Set {
    /// The file that is wanted.
    name: String,
    /// The way through the folder: the next one is read before anybody asks for it.
    forward: bool,
    /// `None`: the one that suits the picture.
    mode: Option<u8>,
    fit: Fit,
    level: u8,
    /// `None`: in the middle.
    at: Option<(i32, i32)>,
    slides: bool,
    seconds: u16,
    /// Pictures of the screen that this one has been seen in the slide show.
    seen: u32,
    tell: bool,
    held: u16,
    /// How long the same was held.
    long: u16,
    /// The mode the screen has, also while there is nothing on it.
    screen: u8,
    /// How much of the new picture is there, of 32, and how much light the one has that is seen.
    fade: u8,
    light: u8,
    /// Samples that didn't come out even.
    rest: u32,
}

pub struct Viewer {
    id: u64,
    first: String,
    set: Set,
    folder: Folder,
    front: Option<Face>,
    /// Being drawn, or already coming.
    back: Option<Face>,
    levels: Arc<Levels>,
    letters: Letters,
    text: Text,
    /// Something to say for a moment.
    note: Option<(String, u16)>,
    /// Pictures of the screen without the one that is wanted.
    waiting: u16,
    rate: u32,
    progress: Progress,
}

impl Viewer {
    pub fn load(game: &Game) -> Result<Self, Error> {
        let data = game.data();
        let head = look_at(data).map_err(|e| Error::Game(e.into()))?;
        let folder = Folder::new(game.name, data).map_err(Error::Game)?;
        // It is only known for sure when all of it was read.
        let art = head.exact && head.width <= WIDEST && head.height <= 576;
        let set = Set {
            name: game.name.into(), forward: true, mode: None, fit: Fit::Whole, level: 0, at: None, slides: false, seconds: TIMES[game.option(System::Viewer, 0)], seen: 0, tell: false, held: 0, long: 0, screen: look::best(&head, art),
            fade: 0, light: 32, rest: 0,
        };
        Ok(Self {
            id: sum(data), first: game.name.into(), set, folder, front: None, back: None, levels: Arc::default(), letters: text::load(), text: Text::default(), note: None, waiting: 0, rate: 0,
            progress: Progress::Starting,
        })
    }

    fn screen_now(&self) -> Screen {
        Screen::of(self.set.screen)
    }

    fn say(&mut self, what: String) {
        self.note = Some((what, 2 * self.screen_now().rate() as u16));
    }

    /// The picture that is wanted, if it is there.
    fn picture(&self) -> Option<&Arc<Picture>> {
        self.folder.get(&self.set.name)?.what.as_ref().ok()
    }

    fn mode_for(&self, p: &Picture) -> u8 {
        let now = self.set.screen;
        self.set.mode.unwrap_or_else(|| {
            // A TV set is dark for a moment when the mode changes.
            let stays = self.set.slides && self.front.is_some() && look::suits(&p.head, p.art, now);
            if stays { now } else { look::best(&p.head, p.art) }
        })
    }

    /// How the picture is to be seen.
    fn look(&self, p: &Picture) -> Look {
        let mode = self.mode_for(p);
        let size = look::size(&p.head, p.art, mode, self.set.fit, self.set.level);
        let screen = Screen::of(mode);
        let middle = ((screen.width as i32 - size.0 as i32) / 2, (screen.height as i32 - size.1 as i32) / 2);
        Look { mode, fit: self.set.fit, level: self.set.level, at: look::place(size, mode, self.set.at.unwrap_or(middle)) }
    }

    /// Of the picture that is wanted, on the screen.
    fn size(&self) -> Option<(usize, usize)> {
        self.picture().map(|p| look::size(&p.head, p.art, self.mode_for(p), self.set.fit, self.set.level))
    }

    /// Another look at the same picture; what is in the middle stays there.
    fn change(&mut self, change: impl FnOnce(&mut Set)) {
        let before = self.picture().map(|p| (self.look(p), self.size().unwrap_or_default()));
        change(&mut self.set);
        self.set.at = before.filter(|_| self.set.level > 0 || self.set.fit != Fit::Whole).and_then(|(look, size)| {
            let p = self.picture()?;
            Some(look::keep_middle(size, &look, self.size()?, self.mode_for(p)))
        });
    }

    fn go_to(&mut self, name: String) {
        self.set.name = name;
        (self.set.level, self.set.at, self.set.seen, self.waiting) = (0, None, 0, 0);
    }

    fn turn(&mut self, forward: bool) {
        self.set.forward = forward;
        if let Some(name) = self.folder.beside(&self.set.name, forward).map(String::from) {
            self.go_to(name);
        }
    }

    /// Nearer or farther, by one step.
    fn zoom(&mut self, level: u8) {
        self.change(|s| s.level = level.min(LEVELS[0].len() as u8 - 1));
        let percent = LEVELS[self.picture().is_some_and(|p| p.art) as usize][self.set.level as usize];
        self.say(if percent.is_multiple_of(100) { format!("x {}", percent / 100) } else { format!("x {}.{}", percent / 100, percent / 10 % 10) });
    }

    fn slide_show(&mut self, on: bool) {
        (self.set.slides, self.set.seen) = (on, 0);
        self.say(if on { format!("Slide show, {} s", self.set.seconds) } else { "Slide show ends".into() });
    }

    /// There is more of it than the screen shows, and arrows go there.
    fn can_go(&self) -> bool {
        let screen = Screen::of(self.picture().map_or(PHOTO, |p| self.mode_for(p)));
        (self.set.level > 0 || self.set.fit == Fit::Dots) && self.size().is_some_and(|(w, h)| w > screen.width || h > screen.height)
    }

    fn take_input(&mut self, input: &Input) {
        let pads = input.pads[0] | input.pads[1];
        let held = PADS.iter().filter(|p| pads.has(p.0)).map(|p| p.1).chain(KEYS.iter().filter(|k| input.keys.has(k.0)).map(|k| k.1)).chain(input.mouse.right.then_some(does::BACK)).fold(0, |all, one| all | one);
        let s = &mut self.set;
        s.long = if held == s.held { s.long.saturating_add(1) } else { 0 };
        let mut new = held & !s.held;
        s.held = held;
        if s.long >= WAIT && (s.long - WAIT).is_multiple_of(AGAIN) {
            new |= held & does::REPEAT;
        }
        let goes = self.can_go();
        if goes {
            self.move_by(held, input);
            new &= !does::ARROWS;
        }
        if new == 0 {
            return;
        }
        let is = |what: u16| new & what != 0;
        let level = self.set.level;
        if is(does::END) {
            self.progress = Progress::Over;
        } else if is(does::BACK) {
            if level > 0 {
                self.zoom(0);
            } else if self.set.slides {
                self.slide_show(false);
            } else {
                self.progress = Progress::Over;
            }
        } else if is(does::RIGHT | does::NEXT) {
            self.turn(true);
        } else if is(does::LEFT | does::BEFORE) {
            self.turn(false);
        } else if is(does::OK) {
            match level as usize + 1 {
                1 => self.slide_show(!self.set.slides),
                last if last == LEVELS[0].len() => self.zoom(0),
                _ => self.zoom(level + 1),
            }
        } else if is(does::UP | does::DOWN) && self.set.slides {
            let now = self.set.seconds;
            let other = if is(does::UP) { TIMES.iter().find(|t| **t > now) } else { TIMES.iter().rev().find(|t| **t < now) };
            self.set.seconds = other.copied().unwrap_or(now);
            self.say(format!("{} s for each", self.set.seconds));
        } else if is(does::UP | does::NEAR) {
            self.zoom(level + 1);
        } else if is(does::DOWN | does::FAR) && level > 0 {
            self.zoom(level - 1);
        } else if is(does::FIT) {
            let next = Fit::ALL[(self.set.fit as usize + 1) % Fit::ALL.len()];
            self.change(|s| s.fit = next.0);
            self.say(next.1.into());
        } else if is(does::MODE) {
            let next = self.set.mode.map_or(0, |m| m + 1);
            self.set_mode(Some(next).filter(|m| (*m as usize) < MODES.len()));
        } else if is(does::TELL) {
            self.set.tell = !self.set.tell;
        }
    }

    fn set_mode(&mut self, mode: Option<u8>) {
        self.change(|s| s.mode = mode);
        let now = self.picture().map_or(self.set.screen, |p| self.mode_for(p));
        self.say(format!("{}{}", if mode.is_none() { "Best mode: " } else { "" }, MODES[now as usize]));
    }

    /// The arrows are held, or the mouse goes.
    fn move_by(&mut self, held: u16, input: &Input) {
        let Some((mode, Some(front))) = self.picture().map(|p| (self.mode_for(p), &self.front)) else { return };
        // One after the other: the new face begins where the old one is.
        if self.back.is_some() || front.name != self.set.name || (front.look.mode, front.look.level, front.look.fit) != (mode, self.set.level, self.set.fit) {
            return;
        }
        let screen = Screen::of(mode);
        // Faster after a while; in an interlaced picture by whole lines of a field.
        let speed = 1 + (self.set.long as i32 / 12).min(3);
        let step = |less: u16, more: u16| ((held & less != 0) as i32 - (held & more != 0) as i32) * speed;
        let mouse = |v: i16| -(v as i32).clamp(-24, 24);
        let x = step(does::LEFT, does::RIGHT) * 1.max(screen.width as i32 / 360) + mouse(input.mouse.x);
        let y = step(does::UP, does::DOWN) * 1.max(screen.height as i32 / 288) + mouse(input.mouse.y);
        if (x, y) == (0, 0) {
            return;
        }
        let (Some(size), look) = (self.size(), front.look) else { return };
        let at = look::place(size, mode, (look.at.0 + x, look.at.1 + y));
        self.set.at = Some(at);
        if let Some(front) = &mut self.front {
            front.go(&self.levels, at);
        }
    }

    /// The slide show goes on when the next picture is there: nobody has to look at a dark screen.
    fn slide(&mut self) {
        let still = self.back.is_none() && self.front.as_ref().is_some_and(|f| f.name == self.set.name);
        if !self.set.slides || !still || self.set.level > 0 {
            return;
        }
        self.set.seen = self.set.seen.saturating_add(1);
        let rate = self.screen_now().rate();
        // What can't be shown is told, but not for long.
        let time = if self.picture().is_some() { self.set.seconds as u32 * rate } else { rate };
        let next = self.folder.beside(&self.set.name, true).and_then(|n| self.folder.get(n)).map(|k| k.name.clone());
        if self.set.seen >= time && let Some(next) = next {
            self.set.forward = true;
            self.go_to(next);
        }
    }

    /// Reads what will be needed, and draws what is wanted.
    fn work(&mut self) {
        let fine = self.picture().zip(self.size()).is_some_and(|(p, size)| {
            // More pixels on the screen than there are.
            p.width < p.head.width && (size.0 * 8 > p.width * 9 && size.1 * 8 > p.height * 9) && self.set.level > 0 || self.set.fit == Fit::Dots && p.width < p.head.width
        });
        let next = self.folder.beside(&self.set.name, self.set.forward).map(String::from);
        let mut wanted = Vec::from([(self.set.name.as_str(), fine)]);
        // Going near needs all the room there is.
        if !fine && let Some(next) = &next {
            wanted.push((next, false));
        }
        // One thing after the other, so that no picture of the screen gets too much: drawing goes first, and a new face begins with nothing but its memory.
        let drawing = self.back.as_ref().is_some_and(|b| !b.is_done());
        self.folder.work(&wanted, if drawing { 0 } else if self.set.fade > 0 { 1 } else { STEPS });
        if self.renew() {
            return;
        }
        match &mut self.back {
            Some(back) if !back.is_done() => back.draw_some(&self.levels),
            _ => self.fade(),
        }
    }

    /// A new face behind the other one, if that isn't what is wanted any more. True: it has just begun.
    fn renew(&mut self) -> bool {
        let Some(kept) = self.folder.get(&self.set.name) else { return false };
        let picture = kept.what.as_ref().ok().cloned();
        let mode = self.set.screen;
        let look = match &picture {
            Some(p) => self.look(p),
            None => Look { mode, fit: Fit::Whole, level: 0, at: (0, 0) },
        };
        let same = |f: &Face| f.name == self.set.name && f.look == look && f.picture.as_ref().map(|p| p.width) == picture.as_ref().map(|p| p.width);
        // One that is coming already comes, and is followed by the next one.
        if self.set.fade > 0 || self.back.as_ref().or(self.front.as_ref()).is_some_and(same) {
            return false;
        }
        // Back again before the other one was there.
        self.back = if self.front.as_ref().is_some_and(same) { None } else { Some(Face::new(&self.set.name, picture, look)) };
        self.back.is_some()
    }

    /// The new face takes the place of the old one: at once if it is the same picture, or little by little.
    fn fade(&mut self) {
        self.set.light = (self.set.light + QUICK).min(32);
        let Some(back) = &self.back else { return };
        let dark = self.front.as_ref().is_none_or(|f| f.look.mode != back.look.mode);
        let mut ready = true;
        if let Some(front) = &self.front
            && (dark || front.name != back.name)
        {
            self.set.fade += if self.set.slides && !dark { GENTLE } else { QUICK };
            ready = self.set.fade >= 32;
        }
        if ready {
            self.set.screen = back.look.mode;
            self.front = self.back.take();
            self.set.fade = 0;
            if dark {
                self.set.light = 0;
            }
        }
    }

    /// What there is to say.
    fn write(&mut self) {
        self.text.clear();
        if let Some((note, _)) = &self.note {
            self.text.add(Ink::Bright, note);
        }
        let screen = self.screen_now();
        // Soon enough that nobody thinks the key was lost.
        if self.waiting as u32 > screen.rate() / 3 {
            self.text.add(Ink::Bright, &format!("Loading {}", self.set.name));
        }
        let Some(front) = &self.front else { return };
        let Some(kept) = self.folder.get(&front.name) else { return };
        match &kept.what {
            Err(why) => {
                self.text.add(Ink::Bright, &front.name);
                self.text.add(Ink::Normal, why);
            }
            Ok(p) if self.set.tell => {
                self.text.add(Ink::Bright, &front.name);
                self.text.add(Ink::Normal, &format!("{} x {} {}{}", p.head.width, p.head.height, p.head.kind, if p.damaged { ", damaged" } else { "" }));
                self.text.add(Ink::Normal, &format!("{} of {}, {}", self.folder.number(&front.name), self.folder.count(), MODES[front.look.mode as usize]));
            }
            _ => {}
        }
    }

    /// For the shell: a file of the folder.
    fn open(&mut self, name: &str) -> bool {
        let name = if name == self.set.name { None } else { Some(self.folder.find(name).map(String::from)) };
        match name {
            None => true,
            Some(None) => false,
            Some(Some(name)) => {
                self.go_to(name);
                true
            }
        }
    }
}

impl Machine for Viewer {
    fn video(&self) -> Video {
        let Screen { width, height, clock, ticks, .. } = self.screen_now();
        Video { width, height, clock, ticks }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        self.take_input(input);
        self.slide();
        self.work();
        self.waiting = if self.folder.get(&self.set.name).is_some() { 0 } else { self.waiting.saturating_add(1) };
        self.note = self.note.take().and_then(|(note, left)| Some((note, left.checked_sub(1)?)));
        self.write();
        if self.front.is_some() && self.progress == Progress::Starting {
            self.progress = Progress::Running;
        }
        // Silence, but as long as the picture.
        let Screen { clock, ticks, .. } = self.screen_now();
        let all = self.set.rest as u64 + self.rate as u64 * ticks as u64;
        self.set.rest = if self.rate == 0 { 0 } else { (all % clock as u64) as u32 };
        sound.resize(sound.len() + (all / clock as u64) as usize * (self.rate > 0) as usize, [0; 2]);
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        let Screen { width, height, .. } = self.screen_now();
        let Some(out) = out.get_mut(..width) else { return };
        match &self.front {
            Some(front) => front.line(y, out),
            None => out.fill(0),
        }
        if let (Some(front), Some(back), 1..) = (&self.front, &self.back, self.set.fade) {
            if front.look.mode == back.look.mode {
                let mut other = [0; WIDEST];
                back.line(y, &mut other[..width]);
                blend(out, &other, self.set.fade as u32);
            } else {
                dim(out, 32 - self.set.fade.min(32) as u32);
            }
        }
        if self.set.light < 32 {
            dim(out, self.set.light as u32);
        }
        self.text.draw(&self.letters, (width, height), y, out);
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
    }

    fn progress(&self) -> &Progress {
        &self.progress
    }

    fn screen(&self) -> Option<&'static str> {
        Some(MODES[self.set.screen as usize])
    }

    fn file(&self) -> Option<&str> {
        Some(&self.set.name)
    }

    fn option(&self, i: usize) -> Option<usize> {
        (i == 0).then(|| nearest(&TIMES, self.set.seconds))
    }

    fn set_option(&mut self, _: usize, value: usize) {
        self.set.seconds = TIMES[value];
    }

    fn wants(&mut self) -> Option<Wish> {
        self.folder.wants()
    }

    fn told(&mut self, answer: &Told) {
        self.folder.told(answer, &self.first);
    }

    /// There is nothing to go back to in a picture.
    fn mark(&mut self, _: &mut Vec<u8>) -> bool {
        false
    }

    fn save_state(&mut self) -> Vec<u8> {
        let mut out = state::begin(STATE, self.id);
        write_set(&self.set, &mut out);
        let note = self.note.as_ref().map(|(text, left)| (text.as_str(), *left as u32 + 1));
        write_text(note.map_or("", |n| n.0), &mut out);
        out.extend(note.map_or(0, |n| n.1).to_le_bytes());
        out.extend(self.waiting.to_le_bytes());
        for face in [&self.front, &self.back] {
            out.push(face.is_some() as u8);
            if let Some(f) = face {
                write_text(&f.name, &mut out);
                write_look(&f.look, &mut out);
                out.extend((f.done as u32).to_le_bytes());
            }
        }
        state::finish(out)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let mut r = Reader(state::open(state, STATE, self.id)?);
        let set = read_set(&mut r)?;
        let (note, left) = (read_text(&mut r)?, r.number()?);
        let waiting = u16::from_le_bytes([r.byte()?, r.byte()?]);
        let mut faces = [None, None];
        for face in &mut faces {
            if r.byte()? != 0 {
                *face = Some((read_text(&mut r)?, read_look(&mut r)?, r.number()? as usize));
            }
        }
        if !r.0.is_empty() {
            return Err(Error::State);
        }
        // Only now, so that a bad one changes nothing.
        self.set = set;
        self.note = left.checked_sub(1).map(|left| (note, left.min(1000) as u16));
        self.waiting = waiting;
        self.progress = Progress::Running;
        self.folder.ask_again();
        // A small picture is there at once, the time for a large one would be missed elsewhere.
        for _ in 0..100 {
            if !self.folder.is_decoding(&self.set.name) {
                break;
            }
            self.folder.work(&[(&self.set.name, false)], 1);
        }
        let mut made = faces.map(|face| {
            let (name, look, done) = face?;
            let kept = self.folder.get(&name)?;
            let mut face = Face::new(&name, kept.what.as_ref().ok().cloned(), look);
            face.draw(&self.levels, done);
            Some(face)
        });
        (self.front, self.back) = (made[0].take(), made[1].take());
        if let Some(front) = &self.front {
            self.set.screen = front.look.mode;
        } else {
            (self.back, self.set.fade, self.set.light, self.progress) = (None, 0, 32, Progress::Starting);
        }
        if self.back.is_none() {
            self.set.fade = 0;
        }
        self.write();
        Ok(())
    }

    fn inside(&mut self) -> &mut dyn Inside {
        self
    }

    fn copy(&self) -> Box<dyn Machine> {
        Box::new(Self {
            id: self.id, first: self.first.clone(), set: self.set.clone(), folder: self.folder.copy(), front: self.front.clone(), back: self.back.clone(), levels: self.levels.clone(),
            letters: self.letters.clone(), text: self.text.clone(), note: self.note.clone(), waiting: self.waiting, rate: self.rate, progress: self.progress.clone(),
        })
    }
}

fn write_text(text: &str, out: &mut Vec<u8>) {
    let text = &text.as_bytes()[..text.len().min(u16::MAX as usize)];
    out.extend((text.len() as u16).to_le_bytes());
    out.extend(text);
}

fn read_text(r: &mut Reader) -> Result<String, Error> {
    let len = u16::from_le_bytes([r.byte()?, r.byte()?]);
    String::from_utf8(r.take(len as usize)?.to_vec()).map_err(|_| Error::State)
}

fn write_look(look: &Look, out: &mut Vec<u8>) {
    out.extend([look.mode, look.fit as u8, look.level]);
    [look.at.0, look.at.1].iter().for_each(|n| out.extend(n.to_le_bytes()));
}

fn read_look(r: &mut Reader) -> Result<Look, Error> {
    let (mode, fit, level) = (r.byte()?, r.byte()?, r.byte()?);
    let at = (r.number()? as i32, r.number()? as i32);
    let fit = Fit::ALL.get(fit as usize).ok_or(Error::State)?.0;
    let right = (mode as usize) < MODES.len() && (level as usize) < LEVELS[0].len() && at.0.unsigned_abs().max(at.1.unsigned_abs()) < 1 << 16;
    if right { Ok(Look { mode, fit, level, at }) } else { Err(Error::State) }
}

/// Everything in it but the place as numbers, in their order.
fn write_set(s: &Set, out: &mut Vec<u8>) {
    write_text(&s.name, out);
    write_look(&Look { mode: s.screen, fit: s.fit, level: s.level, at: s.at.unwrap_or_default() }, out);
    let numbers = [
        s.forward as u32, s.mode.map_or(0, |m| m as u32 + 1), s.at.is_some() as u32, s.slides as u32, s.seconds as u32, s.seen, s.tell as u32, s.held as u32, s.long as u32, s.fade as u32,
        s.light as u32, s.rest,
    ];
    numbers.iter().for_each(|n| out.extend(n.to_le_bytes()));
}

fn read_set(r: &mut Reader) -> Result<Set, Error> {
    let name = read_text(r)?;
    let look = read_look(r)?;
    let mut n = [0; 12];
    for n in &mut n {
        *n = r.number()?;
    }
    if n[1] as usize > MODES.len() || !(1..=LONGEST as u32).contains(&n[4]) || n[9] > 32 || n[10] > 32 {
        return Err(Error::State);
    }
    Ok(Set {
        name, forward: n[0] != 0, mode: n[1].checked_sub(1).map(|m| m as u8), fit: look.fit, level: look.level, at: (n[2] != 0).then_some(look.at), slides: n[3] != 0, seconds: n[4] as u16,
        seen: n[5], tell: n[6] != 0, held: n[7] as u16, long: n[8] as u16, screen: look.mode, fade: n[9] as u8, light: n[10] as u8, rest: n[11],
    })
}
