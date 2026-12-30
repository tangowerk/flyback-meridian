//! The music player: an app of Beam's own. Plays the song it was started with, then the others of its folder, one after the other.
//!
//! | key | pad | |
//! |---|---|---|
//! | left, right | the same | the song before, the next one; of a SID file with several tunes first these |
//! | up, down | the same | the list of songs; Enter plays the one that is chosen there |
//! | Enter, space | below, Start | pause |
//! | Page up, Page down, comma, full stop | shoulders | back and forward in the song, a pattern at a time; in a SID file a tune |
//! | Home | | from the start |
//! | Tab, V | Select, above | another picture |
//! | 1 to 0 | | a channel on and off; M: all of them on |
//! | R | left | this song again and again |
//! | C | | the sound chip of a SID file: the one it asks for, 6581, 8580 |
//! | Backspace | right | the list goes away |
//! | Escape | | the end |
//!
//! Of a mouse the left button is Enter, the right one Backspace, and the wheel goes through the list (as keys, from the kernel).
//!
//! While a song plays the next one is read already, in pieces, and undone in pieces: it begins with the very next sample. What is on the
//! screen is in picture.rs.

mod lengths;
mod music;
mod picture;
mod sid;
mod values;

use alloc::{boxed::Box, format, string::String, sync::Arc, vec, vec::Vec};

use luneo_beam_tune::{BARS, Bar, Keep, Kept, Player as Tune, Reader, Spectrum, Waves};

use crate::inside::Inside;
use crate::state;
use crate::{Error, Game, Input, MOST, Machine, Pad, Progress, System, Told, Video, Wish, nearest, sum};
use lengths::Lengths;
use music::{Music, Raw, Source};
use picture::{Fonts, Scene};

const STATE: &[u8; 4] = b"PLY2";
/// Of the time before SID files: without what is set for them.
const OLD_STATE: &[u8; 4] = b"PLY1";
/// 288p50: 125 beats a minute, the speed of most songs, are 50 ticks a second.
const MODE: &str = "288p50";
pub const WIDTH: usize = 720;
pub const HEIGHT: usize = 288;
const CLOCK: u32 = 13_500_000;
const TICKS: u32 = 864 * 312;
/// Without a rate of the outside.
const RATE: u32 = 48_000;
/// Of all files in memory, and of one: a guest has 32 MB, and the file it was started with takes some of them, too.
const ROOM: u64 = 16 << 20;
const LARGEST: u64 = 12 << 20;
/// What identifies a song: a sum of its beginning.
const HEAD: usize = 1 << 16;

/// Seconds that a tune of a SID file plays, by the option.
const LENGTHS: [u16; 6] = [60, 120, 180, 300, 600, 0];
/// Place of the last one.
const ENDLESS: usize = LENGTHS.len() - 1;

/// Pictures that the list stays without a key, and a message.
const LIST: u16 = 300;
const MESSAGE: u16 = 250;
/// Pictures until a held key repeats, and between repeats.
const REPEAT: (u16, u16) = (20, 5);
/// Pictures without sound until the picture gets darker.
const DARK: u32 = 50 * 60;

mod button {
    pub const LEFT: u32 = 1;
    pub const RIGHT: u32 = 1 << 1;
    pub const UP: u32 = 1 << 2;
    pub const DOWN: u32 = 1 << 3;
    pub const OK: u32 = 1 << 4;
    pub const PAUSE: u32 = 1 << 5;
    pub const CLOSE: u32 = 1 << 6;
    pub const VIEW: u32 = 1 << 7;
    pub const BACK: u32 = 1 << 8;
    pub const FORTH: u32 = 1 << 9;
    pub const START: u32 = 1 << 10;
    pub const AGAIN: u32 = 1 << 11;
    pub const ALL: u32 = 1 << 12;
    pub const END: u32 = 1 << 13;
    pub const CHIP: u32 = 1 << 14;
    /// And nine more for the other channels.
    pub const MUTE: u32 = 1 << 16;
    pub const REPEATED: u32 = UP | DOWN | BACK | FORTH;
}

/// By the keys' usages.
const KEYS: [(u8, u32); 22] = {
    use button::*;
    [
        (0x50, LEFT), (0x4F, RIGHT), (0x52, UP), (0x51, DOWN), (0x28, OK), (0x58, OK), (0x2C, PAUSE), (0x2A, CLOSE), (0x2B, VIEW), (0x19, VIEW), (0x4B, BACK), (0x36, BACK),
        (0x4E, FORTH), (0x37, FORTH), (0x4A, START), (0x15, AGAIN), (0x10, ALL), (0x29, END), (0x06, CHIP), (0x1E, MUTE), (0x1F, MUTE << 1), (0x20, MUTE << 2),
    ]
};
const PADS: [(Pad, u32); 12] = {
    use button::*;
    [
        (Pad::LEFT, LEFT), (Pad::RIGHT, RIGHT), (Pad::UP, UP), (Pad::DOWN, DOWN), (Pad::FIRE, OK), (Pad::START, PAUSE), (Pad::EAST, CLOSE), (Pad::SELECT, VIEW), (Pad::NORTH, VIEW),
        (Pad::L, BACK), (Pad::R, FORTH), (Pad::WEST, AGAIN),
    ]
};

fn held(input: &Input) -> u32 {
    let keys = KEYS.iter().filter(|(key, _)| input.keys.has(*key)).map(|(_, b)| b);
    let pads = PADS.iter().filter(|(pad, _)| input.pads.iter().any(|p| p.has(*pad))).map(|(_, b)| b);
    // The digits lie side by side, 4 to 0 are the rest of them.
    let digits = (3..10u8).filter(|i| input.keys.has(0x1E + i)).fold(0, |all, i| all | button::MUTE << i);
    keys.chain(pads).chain(input.mouse.right.then_some(&button::CLOSE)).fold(digits, |all, b| all | b)
}

/// A song that is ready to be played.
#[derive(Clone)]
struct Record {
    name: String,
    /// Of its file.
    mark: u64,
    source: Source,
}

/// A song on its way from the card.
struct Load {
    name: String,
    data: Vec<u8>,
    /// All of it is here.
    whole: bool,
    /// Its samples still have to be undone.
    song: Option<Box<Raw>>,
    mark: u64,
}

/// A wish on its way.
#[derive(Clone, Copy, PartialEq)]
enum Asked {
    Nothing,
    Names,
    /// Of the file that is being read; of one that nobody wants any more.
    Piece,
    Stale,
    /// Of the list of lengths.
    Lengths,
}

/// Where a state goes on, once its song is there.
#[derive(Clone)]
struct Resume {
    name: String,
    mark: u64,
    tune: Vec<u8>,
}

/// What a person has set, and what the picture depends on: all of it is kept.
#[derive(Clone)]
struct Desk {
    paused: bool,
    /// The same song again and again.
    again: bool,
    /// In percent.
    volume: u8,
    /// Which picture.
    view: u8,
    /// For SID files: the chip as in `sid::Sid::model`, and seconds until the next one, 0: endless.
    chip: u8,
    length: u16,
    /// Pictures that the list still stays, and the song chosen in it.
    list: u16,
    chosen: usize,
    /// Buttons of the last picture, and for how many pictures.
    held: u32,
    since: u16,
    /// From 0 to 1, as a sudden pause would click.
    open: f32,
    /// Of what is too loud.
    limit: f32,
    /// Of a sample, for the next picture.
    rest: u32,
    pictures: u32,
    /// Without a sound.
    idle: u32,
    /// How loud the channels were lately, and the bars.
    lamps: [u8; 32],
    bars: [Bar; BARS],
}

pub struct Player {
    /// Sum of the file it was started with.
    id: u64,
    desk: Desk,
    record: Record,
    tune: Music,
    rate: u32,
    waves: Waves,
    spectrum: Box<Spectrum>,
    /// The song before, on its way out, how loud it still is, and how much of that goes with every sample.
    leaving: Option<(Music, f32, f32)>,
    /// The songs of the folder; `None`: nobody has told yet.
    names: Option<Vec<(String, u64)>>,
    /// Those that can't be played.
    broken: Vec<String>,
    asked: Asked,
    load: Option<Load>,
    ready: Option<Record>,
    lengths: Lengths,
    /// The song to play as soon as it is ready, and which way to go if it can't be played.
    wanted: Option<(usize, bool)>,
    resume: Option<Resume>,
    message: Option<(String, u16)>,
    over: bool,
    fonts: Arc<Fonts>,
    scene: Scene,
}

fn mark(data: &[u8]) -> u64 {
    sum(&data[..data.len().min(HEAD)]) ^ data.len() as u64
}

impl Player {
    pub fn load(game: &Game) -> Result<Self, Error> {
        let data = game.data();
        let mut song = Raw::read(data.into()).map_err(|why| Error::Game(why.into()))?;
        while !song.unpack(usize::MAX) {}
        let source = song.ready();
        let name = game.name.rsplit('/').next().unwrap_or_default().into();
        let desk = Desk {
            paused: false,
            again: false,
            volume: 100,
            view: 0,
            chip: 0,
            length: 0,
            list: 0,
            chosen: 0,
            held: 0,
            since: 0,
            open: 1.0,
            limit: 1.0,
            rest: 0,
            pictures: 0,
            idle: 0,
            lamps: [0; 32],
            bars: [Bar::default(); BARS],
        };
        let mut player = Self {
            id: sum(data),
            desk,
            tune: Music::new(&source, RATE),
            record: Record { name, mark: mark(data), source },
            rate: RATE,
            waves: Waves::default(),
            spectrum: Box::new(Spectrum::new()),
            leaving: None,
            names: None,
            broken: Vec::new(),
            asked: Asked::Nothing,
            load: None,
            ready: None,
            lengths: Lengths::default(),
            wanted: None,
            resume: None,
            message: None,
            over: false,
            fonts: Arc::new(Fonts::new()),
            scene: Scene::default(),
        };
        player.lengths.look_for(player.record.source.sum);
        (0..System::Player.options().len()).for_each(|i| player.set_option(i, game.option(System::Player, i)));
        player.draw();
        Ok(player)
    }

    /// A copy starts with nothing on its way.
    fn twin(&self) -> Self {
        Self {
            id: self.id,
            desk: self.desk.clone(),
            record: self.record.clone(),
            tune: self.tune.clone(),
            rate: self.rate,
            waves: self.waves.clone(),
            spectrum: self.spectrum.clone(),
            leaving: self.leaving.clone(),
            names: self.names.clone(),
            broken: self.broken.clone(),
            asked: Asked::Nothing,
            load: None,
            ready: self.ready.clone(),
            lengths: self.lengths.clone(),
            wanted: self.wanted,
            resume: self.resume.clone(),
            message: self.message.clone(),
            over: self.over,
            fonts: self.fonts.clone(),
            scene: self.scene.clone(),
        }
    }

    /// Samples per second; without sound time goes on as it did.
    fn hz(&self) -> u32 {
        if self.rate == 0 { RATE } else { self.rate }
    }

    fn songs(&self) -> &[(String, u64)] {
        self.names.as_deref().unwrap_or_default()
    }

    /// Place in the list of the song that plays.
    fn playing(&self) -> usize {
        self.songs().iter().position(|(n, _)| n.eq_ignore_ascii_case(&self.record.name)).unwrap_or(0)
    }

    /// The song that plays had to make room for another one, which isn't there yet.
    fn is_gone(&self) -> bool {
        self.record.source.sid.is_none() && self.record.source.song.size() == 0
    }

    fn is_broken(&self, i: usize) -> bool {
        self.songs().get(i).is_none_or(|(name, size)| *size > LARGEST || self.broken.contains(name))
    }

    /// The song behind this one, or before it, all around the list. `None`: there is no other that can be played.
    fn beside(&self, from: usize, back: bool) -> Option<usize> {
        let (n, now) = (self.songs().len(), self.playing());
        (1..n).map(|i| (from + if back { n - i } else { i }) % n).find(|i| *i != now && !self.is_broken(*i))
    }

    fn play_song(&mut self, i: usize, back: bool) {
        self.resume = None;
        if i == self.playing() && !self.is_gone() {
            self.wanted = None;
            self.tune.seek(0);
        } else {
            self.wanted = Some((i, back));
        }
        self.desk.paused = false;
    }

    fn step(&mut self, back: bool) {
        if self.wanted.is_none() && self.tune.sid().is_some() && self.seek(back) {
            return;
        }
        // Pressed several times it counts from the one that is wanted.
        let from = self.wanted.map_or(self.playing(), |w| w.0);
        match self.beside(from, back) {
            Some(i) => self.play_song(i, back),
            None => self.tune.seek(0),
        }
    }

    /// Patterns back or forward, or tunes. False: there are no more.
    fn seek(&mut self, back: bool) -> bool {
        let ((order, row), last) = (self.tune.now(), self.record.source.song.orders.len() - 1);
        let to = match back {
            // From the middle of one to its start.
            true if row >= 8 => order,
            true if order == 0 && self.tune.sid().is_some() => return false,
            true => order.saturating_sub(1),
            false if order >= last => return false,
            false => order + 1,
        };
        self.tune.seek(to);
        true
    }

    fn press(&mut self, input: &Input) {
        use button::*;
        let now = held(input);
        let desk = &mut self.desk;
        let mut new = now & !desk.held;
        desk.since = if now == desk.held { desk.since.saturating_add(1) } else { 0 };
        if desk.since >= REPEAT.0 && (desk.since - REPEAT.0).is_multiple_of(REPEAT.1) {
            new |= now & REPEATED;
        }
        desk.held = now;
        if new == 0 {
            return;
        }
        desk.idle = 0;
        let has = |b: u32| new & b != 0;
        if has(UP) || has(DOWN) {
            let n = self.names.as_ref().map_or(0, Vec::len);
            if self.desk.list == 0 {
                self.desk.chosen = self.playing();
            } else if n > 0 {
                self.desk.chosen = (self.desk.chosen + if has(UP) { n - 1 } else { 1 }) % n;
            }
            self.desk.list = LIST;
        }
        if has(OK) && self.desk.list > 0 && !self.songs().is_empty() {
            let chosen = self.desk.chosen;
            self.desk.list = 0;
            if self.is_broken(chosen) {
                self.say(format!("{} can't be played", self.songs().get(chosen).map_or("", |s| &s.0)));
            } else if chosen != self.playing() {
                self.play_song(chosen, false);
            } else {
                self.desk.paused = false;
            }
        } else if has(OK | PAUSE) {
            self.desk.paused ^= true;
        }
        if has(CLOSE) {
            self.desk.list = 0;
        }
        if has(LEFT) != has(RIGHT) {
            self.step(has(LEFT));
        }
        if has(BACK) != has(FORTH) {
            self.seek(has(BACK));
        }
        if has(START) {
            self.tune.seek(0);
        }
        if has(VIEW) {
            self.desk.view = (self.desk.view + 1) % picture::VIEWS;
        }
        self.desk.again ^= has(AGAIN);
        self.tune.mute(if has(ALL) { 0 } else { self.tune.muted() ^ new >> 16 });
        if has(CHIP) && self.tune.sid().is_some() {
            self.desk.chip = (self.desk.chip + 1) % 3;
            self.say(["The chip that the file asks for", "Chip 6581", "Chip 8580"][self.desk.chip as usize].into());
        }
        self.over |= has(END);
    }

    fn say(&mut self, what: String) {
        self.message = Some((what, MESSAGE));
    }

    /// The song that is needed next.
    fn needed(&self) -> Option<String> {
        if let Some(resume) = &self.resume {
            return Some(resume.name.clone());
        }
        let i = match self.wanted {
            Some((i, _)) => i,
            None if self.desk.again => return None,
            None => self.beside(self.playing(), false)?,
        };
        let (name, size) = self.songs().get(i)?;
        // Two large ones have no room side by side: then the next one comes only when this one is over.
        (self.wanted.is_some() || size + self.record.source.song.size() as u64 <= ROOM).then(|| name.clone())
    }

    /// One step towards the next song, never more than a picture has time for.
    fn fetch(&mut self) {
        let needed = self.needed();
        if self.load.as_ref().is_some_and(|l| needed.as_ref() != Some(&l.name)) {
            self.load = None;
            if self.asked == Asked::Piece {
                self.asked = Asked::Stale;
            }
        }
        let Some(name) = needed else { return };
        if self.ready.as_ref().is_some_and(|r| r.name == name) {
            if self.resume.is_some() {
                self.go_on();
            } else if self.wanted.is_some() {
                self.change(0.06);
            }
            return;
        }
        self.ready = None;
        let Some(load) = &mut self.load else {
            // Without its size nobody knows whether there is room.
            if self.names.is_none() {
                return;
            }
            let size = self.songs().iter().find(|(n, _)| *n == name).map_or(0, |s| s.1);
            if size + self.record.source.song.size() as u64 > ROOM {
                self.quieten();
            }
            self.load = Some(Load { name, data: Vec::with_capacity(size.min(LARGEST) as usize), whole: false, song: None, mark: 0 });
            return;
        };
        if let Some(song) = &mut load.song {
            if song.unpack(MOST) {
                self.ready = self.load.take().and_then(|l| Some(Record { name: l.name, mark: l.mark, source: l.song?.ready() }));
            }
        } else if load.whole {
            load.mark = mark(&load.data);
            match Raw::read(core::mem::take(&mut load.data)) {
                Ok(song) => load.song = Some(Box::new(song)),
                Err(why) => self.fail(why),
            }
        }
    }

    /// Seconds until a SID file's tune is over, 0: never. What the list says, and then it gets softer.
    fn limit(&self) -> u16 {
        match (self.desk.length, self.tune.sid().and_then(|s| self.lengths.all.get(s.song()))) {
            (0, _) => 0,
            (_, Some(known)) => known.saturating_add(sid::FADE as u16),
            (length, None) => length,
        }
    }

    /// The song that was to come can't be played.
    fn fail(&mut self, why: &str) {
        let Some(load) = self.load.take() else { return };
        self.say(format!("{}: {why}", load.name));
        self.broken.push(load.name);
        self.resume = None;
        // Another one, or the one again that had to go for it.
        let next = self.wanted.and_then(|(i, back)| Some((self.beside(i, back)?, back)));
        let old = Some(self.playing()).filter(|i| self.is_gone() && !self.is_broken(*i));
        self.wanted = next.or(old.map(|i| (i, false)));
    }

    /// Makes room.
    fn quieten(&mut self) {
        self.leaving = None;
        self.record.source = Source::silence();
        self.tune = Music::new(&self.record.source, self.hz());
    }

    /// The song that is ready plays from now on. `fade`: seconds until the old one is gone.
    fn change(&mut self, fade: f32) {
        let Some(record) = self.ready.take() else { return };
        let new = Music::new(&record.source, self.hz());
        let mut old = core::mem::replace(&mut self.tune, new);
        old.hold();
        self.leaving = Some((old, 1.0, 1.0 / (fade * self.hz() as f32)));
        self.record = record;
        self.lengths.look_for(self.record.source.sum);
        self.wanted = None;
        self.desk.lamps = [0; 32];
    }

    /// Where the state was made, now that its song is there.
    fn go_on(&mut self) {
        let (Some(record), Some(resume)) = (self.ready.take(), self.resume.take()) else { return };
        let mut tune = Music::new(&record.source, RATE);
        if record.mark != resume.mark || !tune.load(&resume.tune, RATE) {
            // Somebody has changed the file: from its start.
            tune = Music::new(&record.source, RATE);
        }
        tune.set_rate(self.hz());
        (self.tune, self.record) = (tune, record);
        self.lengths.look_for(self.record.source.sum);
    }

    /// Goes on by so many samples; without a list time only passes.
    fn listen(&mut self, count: usize, mut sound: Option<&mut Vec<[i16; 2]>>) {
        self.waves.begin(self.record.source.song.channels);
        let stopped = self.resume.is_some() || self.desk.paused && (self.desk.open == 0.0 || sound.is_none());
        if stopped {
            if let Some(sound) = sound {
                sound.resize(sound.len() + count, [0; 2]);
                (0..count).for_each(|_| self.spectrum.push([0; 2]));
            }
            return;
        }
        let mut mixed = vec![[0.0; 2]; if sound.is_some() { count } else { 0 }];
        let mut done = 0;
        let mut to_end = !self.desk.again;
        let tunes = self.record.source.song.orders.len();
        let limit = self.limit();
        if let Music::Sid(sid) = &mut self.tune {
            (sid.model, sid.limit) = (self.desk.chip, limit);
        }
        if let Some(sid) = self.tune.sid() {
            // Where nothing follows it goes on, as it has no end of its own.
            to_end &= sid.song() + 1 < tunes || self.wanted.is_none() && self.beside(self.playing(), false).is_some();
        }
        while done < count {
            done += match sound {
                Some(_) => self.tune.play(&mut mixed[done..], Some(&mut self.waves), to_end),
                None => self.tune.skip(count - done, to_end),
            };
            if done < count {
                // It is over.
                if self.wanted.is_none() && self.tune.sid().is_some_and(|s| s.song() + 1 < tunes) {
                    self.seek(false);
                    continue;
                }
                to_end = false;
                if self.ready.is_some() && self.wanted.is_none() {
                    self.leaving = None;
                    self.change(0.3);
                    self.waves.begin(self.record.source.song.channels);
                } else if self.wanted.is_none() {
                    // It isn't here yet: so long the old one goes on. Or there is none.
                    self.wanted = self.beside(self.playing(), false).map(|i| (i, false));
                }
            }
        }
        if let Some((tune, loud, step)) = &mut self.leaving {
            let mut old = vec![[0.0; 2]; mixed.len()];
            tune.play(&mut old, None, false);
            for (to, from) in mixed.iter_mut().zip(old) {
                *loud = (*loud - *step).max(0.0);
                to.iter_mut().zip(from).for_each(|(to, from)| *to += from * *loud);
            }
            if *loud == 0.0 || sound.is_none() {
                self.leaving = None;
            }
        }
        let Some(sound) = &mut sound else { return };
        let desk = &mut self.desk;
        // The ear hears powers.
        let volume = (desk.volume as f32 / 100.0) * (desk.volume as f32 / 100.0) * Tune::LOUDNESS;
        let way = if desk.paused { -1.0 / 480.0 } else { 1.0 / 480.0 };
        for sample in mixed {
            desk.open = (desk.open + way).clamp(0.0, 1.0);
            // Many channels at once are too much: then all gets softer, and slowly louder again.
            let peak = sample[0].abs().max(sample[1].abs()) * Tune::LOUDNESS;
            desk.limit = (desk.limit + 0.000_002).min(1.0);
            if peak * desk.limit > 0.97 {
                desk.limit = 0.97 / peak;
            }
            let sample = sample.map(|s| (s * volume * desk.open * desk.limit * 32767.0) as i16);
            self.spectrum.push(sample);
            sound.push(sample);
        }
    }

    /// What is seen of it.
    fn look(&mut self) {
        let desk = &mut self.desk;
        desk.pictures = desk.pictures.wrapping_add(1);
        desk.idle = if desk.paused { desk.idle.saturating_add(1) } else { 0 };
        desk.list = desk.list.saturating_sub(1);
        for (i, lamp) in desk.lamps.iter_mut().enumerate() {
            let now = self.waves.of(i).iter().map(|s| s.unsigned_abs().min(127)).max().unwrap_or(0);
            *lamp = now.max(lamp.saturating_sub(6));
        }
        self.message = self.message.take().and_then(|(what, left)| Some((what, left.checked_sub(1)?)));
        self.draw();
    }

    fn draw(&mut self) {
        // Its lists are used again.
        let mut scene = core::mem::take(&mut self.scene);
        scene.draw(self);
        self.scene = scene;
    }

    /// Everything behind the names. The song that is meant has to be there.
    fn keep(desk: &mut Desk, spectrum: &mut Spectrum, old: bool, to: &mut dyn Keep) {
        if !old {
            desk.chip.keep(to);
            desk.length.keep(to);
        }
        desk.keep(to);
        // Whatever was read, it goes on.
        (desk.volume, desk.view, desk.list) = (desk.volume.min(100), desk.view % picture::VIEWS, desk.list.min(LIST));
        [&mut desk.open, &mut desk.limit].into_iter().filter(|n| !(0.0..=1.0).contains(*n)).for_each(|n| *n = 1.0);
        spectrum.keep(to);
    }
}

impl Kept for Desk {
    fn keep(&mut self, to: &mut dyn Keep) {
        let Self { paused, again, volume, view, chip: _, length: _, list, chosen, held, since, open, limit, rest, pictures, idle, lamps, bars } = self;
        [paused, again].into_iter().for_each(|b| b.keep(to));
        [volume, view].into_iter().for_each(|b| b.keep(to));
        [list, since].into_iter().for_each(|n| n.keep(to));
        chosen.keep(to);
        [held, rest, pictures, idle].into_iter().for_each(|n| n.keep(to));
        [open, limit].into_iter().for_each(|n| n.keep(to));
        lamps.keep(to);
        for bar in bars {
            bar.now.keep(to);
            bar.peak.keep(to);
        }
    }
}

impl Machine for Player {
    fn video(&self) -> Video {
        Video { width: WIDTH, height: HEIGHT, clock: CLOCK, ticks: TICKS }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        self.press(input);
        self.fetch();
        if self.rate == 0 {
            self.listen((RATE as u64 * TICKS as u64 / CLOCK as u64) as usize, None);
        } else {
            let all = self.desk.rest as u64 + self.rate as u64 * TICKS as u64;
            self.desk.rest = (all % CLOCK as u64) as u32;
            self.listen((all / CLOCK as u64) as usize, Some(sound));
            self.desk.bars = self.spectrum.look();
        }
        self.look();
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        self.scene.line(y, &self.fonts, out);
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
        let rate = self.hz();
        self.tune.set_rate(rate);
        if let Some((tune, ..)) = &mut self.leaving {
            tune.set_rate(rate);
        }
    }

    fn progress(&self) -> &Progress {
        if self.over { &Progress::Over } else { &Progress::Running }
    }

    /// Nobody goes back in a song by its marks: it has keys for that.
    fn mark(&mut self, _: &mut Vec<u8>) -> bool {
        false
    }

    fn save_state(&mut self) -> Vec<u8> {
        let mut out = state::begin(STATE, self.id);
        let (name, mark) = match &self.resume {
            Some(r) => (&r.name, r.mark),
            // Nothing plays until the next one is there: then from its start, as no song has this mark.
            None if self.is_gone() => (self.wanted.and_then(|(i, _)| self.songs().get(i)).map_or(&self.record.name, |s| &s.0), 0),
            None => (&self.record.name, self.record.mark),
        };
        name.as_bytes().to_vec().keep(&mut out);
        { mark }.keep(&mut out);
        Self::keep(&mut self.desk, &mut self.spectrum, false, &mut out);
        match &self.resume {
            Some(resume) => out.extend(&resume.tune),
            None => {
                out.extend(self.tune.save(RATE));
            }
        }
        state::finish(out)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let (old, inside) = match state::open(state, STATE, self.id) {
            Ok(inside) => (false, inside),
            Err(_) => (true, state::open(state, OLD_STATE, self.id)?),
        };
        let mut reader = Reader::new(inside);
        let (mut name, mut mark) = (Vec::<u8>::new(), 0u64);
        name.keep(&mut reader);
        mark.keep(&mut reader);
        let name = String::from_utf8(name).map_err(|_| Error::State)?;
        // Only at the end, so that a bad one changes nothing.
        let mut new = self.twin();
        Self::keep(&mut new.desk, &mut new.spectrum, old, &mut reader);
        (new.wanted, new.resume, new.leaving, new.message, new.over) = (None, None, None, None, false);
        if mark == self.record.mark && !self.is_gone() {
            new.record.name = name;
            new.tune = Music::new(&self.record.source, RATE);
            if !new.tune.load(reader.left, RATE) {
                return Err(Error::State);
            }
            new.tune.set_rate(self.hz());
        } else {
            new.resume = Some(Resume { name, mark, tune: reader.left.into() });
        }
        if reader.ended {
            return Err(Error::State);
        }
        new.waves.begin(0);
        new.draw();
        *self = new;
        Ok(())
    }

    fn inside(&mut self) -> &mut dyn Inside {
        self
    }

    fn screen(&self) -> Option<&'static str> {
        Some(MODE)
    }

    fn file(&self) -> Option<&str> {
        Some(self.resume.as_ref().map_or(&self.record.name, |r| &r.name))
    }

    fn option(&self, i: usize) -> Option<usize> {
        let desk = &self.desk;
        Some(match i {
            0 => desk.chip.into(),
            1 if desk.length == 0 => ENDLESS,
            1 => nearest(&LENGTHS[..ENDLESS], desk.length),
            2 => desk.view.into(),
            3 => (desk.volume as usize + 5) / 10,
            4 => desk.again.into(),
            _ => return None,
        })
    }

    fn set_option(&mut self, i: usize, value: usize) {
        let desk = &mut self.desk;
        match i {
            0 => desk.chip = value as u8,
            1 => desk.length = LENGTHS[value],
            2 => desk.view = value as u8,
            3 => desk.volume = value as u8 * 10,
            _ => desk.again = value != 0,
        }
    }

    fn wants(&mut self) -> Option<Wish> {
        if self.asked != Asked::Nothing {
            return None;
        }
        if self.names.is_none() {
            self.asked = Asked::Names;
            return Some(Wish::Names);
        }
        let Some(load) = self.load.as_ref().filter(|l| !l.whole) else {
            let (file, from) = self.lengths.wants()?;
            self.asked = Asked::Lengths;
            return Some(Wish::Read { file: file.into(), from, len: lengths::PIECE });
        };
        self.asked = Asked::Piece;
        Some(Wish::Read { file: load.name.clone(), from: load.data.len() as u64, len: MOST })
    }

    fn told(&mut self, answer: &Told) {
        match (core::mem::replace(&mut self.asked, Asked::Nothing), answer) {
            (Asked::Names, Told::Names(names)) => self.names = Some(names.clone()),
            (Asked::Names, _) => self.names = Some(Vec::new()),
            (Asked::Piece, Told::Read(piece)) => {
                if let Some(load) = &mut self.load {
                    // It has grown since its size was told: there is no room for that.
                    if load.data.len() + piece.len() > load.data.capacity() {
                        return self.fail("there is no room for it");
                    }
                    load.data.extend_from_slice(piece);
                    load.whole = piece.len() < MOST;
                }
            }
            (Asked::Piece, Told::Failed(why)) => self.fail(why),
            (Asked::Lengths, _) => self.lengths.told(answer),
            _ => {}
        }
    }

    fn copy(&self) -> Box<dyn Machine> {
        Box::new(self.twin())
    }
}
