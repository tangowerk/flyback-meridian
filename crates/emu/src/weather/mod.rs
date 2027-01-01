//! Clock and weather: a large clock, the weather now, the next hours and days. The data comes from Open-Meteo (CC BY 4.0), and only after a person
//! has said for which place. That and the last answer are in the notes of the app, so that something is there without a network, too.

mod forecast;
mod picture;

use alloc::{boxed::Box, format, string::{String, ToString}, sync::Arc, vec::Vec};

use forecast::{Forecast, Place, places, search};
use picture::Drops;

use crate::caller::{Caller, State};
use crate::inside::{Value, Values};
use crate::page::{self, CLOCK, Entry, HEIGHT, MICROS, Page, TICKS, Taps, Typed, WIDTH, button};
use crate::state::{self, Reader};
use crate::{Error, Input, Inside, Machine, Progress, Told, Video, Wish};

const STATE: &[u8; 4] = b"WTH1";
/// Never more often than this, in seconds.
const EVERY: u64 = 15 * 60;
/// The clock of the device is looked at so often, in pictures.
const LOOK: u32 = 100;
/// After a change it is noted, in pictures: whoever goes through the pages writes only once.
const SETTLED: u16 = 150;
/// Of an answer that is noted.
const NOTED: usize = 12 << 10;
const VIEWS: u8 = 3;

/// What people set, and the last answer: all that is noted.
#[derive(Clone, Default)]
struct Kept {
    place: Option<Place>,
    fahrenheit: bool,
    /// The clock goes to 12.
    twelve: bool,
    view: u8,
    /// When Open-Meteo was asked last, in seconds since 1970.
    asked: u64,
    answer: Arc<Vec<u8>>,
}

impl Kept {
    fn text(&self) -> String {
        let mut out = String::from("# Weather: what is set, and the last answer\n");
        if let Some(place) = &self.place {
            out += &format!("place {}\n", place.line());
        }
        out += &format!("degrees {}\nclock {}\nview {}\nasked {}\n", if self.fahrenheit { "fahrenheit" } else { "celsius" }, if self.twelve { 12 } else { 24 }, self.view, self.asked);
        if let Some(answer) = core::str::from_utf8(&self.answer).ok().filter(|a| !a.is_empty() && a.len() <= NOTED) {
            out += &format!("answer {answer}\n");
        }
        out
    }

    /// What nobody understands stays as usual.
    fn read(text: &str) -> Self {
        let mut kept = Self::default();
        for (name, value) in text.lines().filter_map(|l| l.split_once(' ')) {
            match name {
                "place" => kept.place = Place::from_line(value),
                "degrees" => kept.fahrenheit = value == "fahrenheit",
                "clock" => kept.twelve = value == "12",
                "view" => kept.view = value.parse().ok().filter(|v| *v < VIEWS).unwrap_or(0),
                "asked" => kept.asked = value.parse().unwrap_or(0),
                "answer" => kept.answer = Arc::new(value.as_bytes().to_vec()),
                _ => {}
            }
        }
        kept
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Main,
    Settings,
    Search,
    Results,
}

/// A wish on its way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    Nothing,
    Layout,
    Notes,
    Time,
    Note,
    Call,
}

#[derive(Clone)]
struct Desk {
    screen: Screen,
    row: u8,
    entry: Entry,
    found: Vec<Place>,
    /// What went wrong last.
    trouble: String,
    /// Seconds since 1970, 0 as long as nobody knows, and what has gone by since.
    now: u64,
    micros: u32,
    zone: i32,
    /// Microseconds until the next question, and how often it went wrong since the last answer.
    wait: u64,
    fails: u8,
    pictures: u32,
    settle: u16,
    taps: Taps,
}

pub struct Weather {
    kept: Kept,
    forecast: Option<Arc<Forecast>>,
    desk: Desk,
    /// The notes were read. Until then nobody is asked for anything.
    read: bool,
    timed: bool,
    asked: Asked,
    caller: Caller<1>,
    /// The question is for places.
    searching: bool,
    page: Page,
    drops: Drops,
    changed: bool,
    over: bool,
    rate: u32,
    rest: u32,
}

impl Weather {
    pub fn load() -> Self {
        let desk = Desk {
            screen: Screen::Main, row: 0, entry: Entry::default(), found: Vec::new(), trouble: String::new(), now: 0, micros: 0, zone: 0, wait: 0, fails: 0, pictures: 0, settle: 0, taps: Taps::default(),
        };
        let mut new = Self {
            kept: Kept::default(), forecast: None, desk, read: false, timed: false, asked: Asked::Nothing, caller: Caller::default(), searching: false, page: Page::default(), drops: Drops::default(), changed: true, over: false, rate: 0, rest: 0,
        };
        new.draw();
        new
    }

    fn draw(&mut self) {
        self.changed = false;
        let mut page = core::mem::take(&mut self.page);
        self.drops = self.paint(&mut page.paint());
        self.page = page;
    }

    fn change(&mut self) {
        (self.desk.settle, self.changed) = (SETTLED, true);
    }

    /// Seconds since 1970, as well as anybody here knows.
    fn now(&self) -> u64 {
        if self.desk.now > 0 { self.desk.now } else { self.forecast.as_ref().map_or(0, |f| f.now.time) }
    }

    /// Until it may be asked again.
    fn look_at_clock(&mut self) {
        let desk = &mut self.desk;
        // After something went wrong it counts from then.
        if desk.fails == 0 && self.caller.at(0).is_none() {
            let since = match desk.now {
                _ if self.kept.asked == 0 || self.kept.answer.is_empty() => EVERY,
                // The clock is set soon after the start, if there is a network.
                0 => return desk.wait = desk.wait.max(if self.timed { 0 } else { EVERY * 1_000_000 }),
                now => now.saturating_sub(self.kept.asked),
            };
            desk.wait = EVERY.saturating_sub(since) * 1_000_000;
        }
    }

    fn take(&mut self, place: Place) {
        self.caller.stop(0);
        let kept = &mut self.kept;
        if kept.place.as_ref() != Some(&place) {
            (kept.place, kept.asked, kept.answer, self.forecast) = (Some(place), 0, Arc::new(Vec::new()), None);
            (self.desk.wait, self.desk.fails) = (0, 0);
        }
        self.desk.trouble.clear();
        self.desk.screen = Screen::Main;
        self.change();
    }

    fn write(&mut self) {
        self.desk.screen = Screen::Search;
        self.desk.entry = Entry::default();
        self.desk.trouble.clear();
    }

    fn press(&mut self, input: &Input) {
        use button::*;
        let (new, down) = self.desk.taps.press(input);
        let has = |b: u16| new & b != 0;
        if self.desk.screen == Screen::Search {
            match self.desk.entry.press(new, &down, &input.keys) {
                Typed::Nothing => return,
                Typed::Changed => self.desk.trouble.clear(),
                Typed::Done => match search(&self.desk.entry.text) {
                    Ok(url) => {
                        self.caller.get(0, url, "", 64 << 10, true);
                        self.searching = true;
                        self.desk.trouble.clear();
                    }
                    Err(why) => self.desk.trouble = why.to_string(),
                },
                Typed::Close => {
                    if self.searching {
                        self.caller.stop(0);
                        self.searching = false;
                    }
                    self.over |= self.kept.place.is_none();
                    self.desk.screen = Screen::Main;
                }
            }
            self.changed = true;
            return;
        }
        if new == 0 {
            return;
        }
        self.changed = true;
        let turn = |at: u8, count: u8| if has(UP) { (at + count - 1) % count } else if has(DOWN) { (at + 1) % count } else { at.min(count - 1) };
        match self.desk.screen {
            Screen::Main => {
                self.over |= has(END);
                if has(OK) {
                    (self.desk.screen, self.desk.row) = (Screen::Settings, 0);
                } else if has(RIGHT | VIEW | DOWN | FORTH) {
                    self.kept.view = (self.kept.view + 1) % VIEWS;
                    self.change();
                } else if has(LEFT | UP | BACK) {
                    self.kept.view = (self.kept.view + VIEWS - 1) % VIEWS;
                    self.change();
                }
            }
            Screen::Settings => {
                self.desk.row = turn(self.desk.row, 4);
                if has(CLOSE | END) {
                    self.desk.screen = Screen::Main;
                } else if has(OK | LEFT | RIGHT) {
                    match self.desk.row {
                        0 if has(OK) => self.write(),
                        1 => self.kept.fahrenheit ^= true,
                        2 => self.kept.twelve ^= true,
                        3 if has(OK) => self.desk.screen = Screen::Main,
                        _ => return,
                    }
                    self.change();
                }
            }
            Screen::Results => {
                self.desk.row = turn(self.desk.row, self.desk.found.len().clamp(1, 7) as u8);
                if has(CLOSE | END) {
                    self.desk.screen = Screen::Search;
                } else if has(OK) {
                    match self.desk.found.get(self.desk.row as usize).cloned() {
                        Some(place) => self.take(place),
                        None => self.desk.screen = Screen::Search,
                    }
                }
            }
            Screen::Search => {}
        }
    }

    /// Time goes by.
    fn pass(&mut self) {
        let desk = &mut self.desk;
        desk.pictures = desk.pictures.wrapping_add(1);
        desk.wait = desk.wait.saturating_sub(MICROS as u64);
        desk.micros += MICROS;
        if desk.micros >= 1_000_000 {
            desk.micros -= 1_000_000;
            if desk.now > 0 {
                desk.now += 1;
                self.changed |= desk.now.is_multiple_of(60);
            }
        }
        desk.settle = desk.settle.saturating_sub(1);
        let before = self.caller.at(0).map(|g| g.state.clone());
        self.caller.pass(MICROS / 1000);
        if let Some(get) = self.caller.take(0) {
            self.answered(get);
        } else if !self.searching && self.read && self.timed && self.desk.wait == 0 && self.caller.at(0).is_none() && self.desk.screen == Screen::Main
            && let Some(url) = self.kept.place.as_ref().and_then(|p| p.question().ok())
        {
            self.caller.get(0, url, "", 64 << 10, true);
        }
        self.changed |= self.caller.at(0).map(|g| g.state.clone()) != before;
        if self.read && self.kept.place.is_none() && self.desk.screen == Screen::Main && !self.over {
            self.write();
            self.changed = true;
        }
    }

    fn answered(&mut self, get: crate::caller::Get) {
        self.changed = true;
        let mut trouble = match &get.state {
            State::Failed(why) => why.clone(),
            _ => String::new(),
        };
        if core::mem::take(&mut self.searching) {
            if trouble.is_empty() {
                match places(&get.body) {
                    Some(list) if !list.is_empty() => (self.desk.found, self.desk.screen, self.desk.row) = (list, Screen::Results, 0),
                    Some(_) => trouble = "No place with this name".to_string(),
                    None => trouble = "the server sends rubbish".to_string(),
                }
            }
            self.desk.trouble = trouble;
            return;
        }
        if trouble.is_empty() {
            match Forecast::read(&get.body) {
                Some(forecast) => {
                    // It is noted as one line.
                    let line = get.body.iter().map(|b| if b.is_ascii_control() { b' ' } else { *b }).collect();
                    self.kept.answer = Arc::new(line);
                    self.kept.asked = if self.desk.now > 0 { self.desk.now } else { forecast.now.time };
                    self.forecast = Some(Arc::new(forecast));
                    (self.desk.wait, self.desk.fails) = (EVERY * 1_000_000, 0);
                    self.desk.trouble.clear();
                    return self.change();
                }
                None => trouble = "the server sends rubbish".to_string(),
            }
        }
        self.desk.trouble = trouble;
        // One that has answered is left alone as always; without a network it is tried again soon.
        self.desk.fails = self.desk.fails.saturating_add(1);
        let minutes = if get.head().is_some() { 15 } else { (1u64 << self.desk.fails.min(5) >> 1).min(15) };
        self.desk.wait = minutes * 60_000_000;
    }

    fn put(&self, out: &mut Vec<u8>) {
        let desk = &self.desk;
        let mut bytes = |b: &[u8]| {
            out.extend((b.len() as u32).to_le_bytes());
            out.extend(b);
        };
        bytes(self.kept.text().as_bytes());
        bytes(desk.entry.text.as_bytes());
        bytes(desk.trouble.as_bytes());
        bytes(desk.found.iter().map(|p| p.line() + "\n").collect::<String>().as_bytes());
        out.extend([desk.screen as u8, desk.row, desk.entry.at.0, desk.entry.at.1, desk.entry.typed as u8, desk.fails]);
        out.extend(desk.now.to_le_bytes());
        out.extend(desk.wait.to_le_bytes());
        [desk.micros, desk.zone as u32, desk.pictures, self.rest].iter().for_each(|n| out.extend(n.to_le_bytes()));
        [desk.settle, desk.taps.held, desk.taps.since].iter().for_each(|n| out.extend(n.to_le_bytes()));
        desk.taps.keys.iter().for_each(|n| out.extend(n.to_le_bytes()));
    }

    fn get(&self, r: &mut Reader) -> Result<Self, Error> {
        fn text(r: &mut Reader) -> Result<String, Error> {
            let n = r.number()? as usize;
            String::from_utf8(r.take(n)?.to_vec()).map_err(|_| Error::State)
        }
        fn long(r: &mut Reader) -> Result<u64, Error> {
            Ok(r.number()? as u64 | (r.number()? as u64) << 32)
        }
        fn short(r: &mut Reader) -> Result<u16, Error> {
            Ok(u16::from_le_bytes([r.byte()?, r.byte()?]))
        }
        let mut new = Self::load();
        new.kept = Kept::read(&text(r)?);
        let desk = &mut new.desk;
        desk.entry.text = text(r)?;
        desk.trouble = text(r)?;
        desk.found = text(r)?.lines().filter_map(Place::from_line).collect();
        desk.screen = [Screen::Main, Screen::Settings, Screen::Search, Screen::Results][r.byte()? as usize % 4];
        desk.row = r.byte()?;
        desk.entry.at = (r.byte()? % 10, r.byte()? % 6);
        if desk.entry.at.1 == 5 {
            desk.entry.at.0 %= 3;
        }
        desk.entry.typed = r.byte()? != 0;
        desk.fails = r.byte()?;
        desk.now = long(r)?.min(1 << 40);
        desk.wait = long(r)?.min(EVERY * 1_000_000);
        desk.micros = r.number()? % 1_000_000;
        desk.zone = (r.number()? as i32).clamp(-90_000, 90_000);
        desk.pictures = r.number()?;
        new.rest = r.number()? % CLOCK;
        desk.settle = short(r)?;
        (desk.taps.held, desk.taps.since) = (short(r)?, short(r)?);
        for word in &mut desk.taps.keys {
            *word = r.number()?;
        }
        new.forecast = Forecast::read(&new.kept.answer).map(Arc::new);
        new.rate = self.rate;
        new.draw();
        Ok(new)
    }

    fn twin(&self) -> Self {
        Self {
            kept: self.kept.clone(), forecast: self.forecast.clone(), desk: self.desk.clone(), read: self.read, timed: self.timed, asked: Asked::Nothing, caller: Caller::default(), searching: false, page: self.page.clone(), drops: self.drops.clone(),
            changed: self.changed, over: self.over, rate: self.rate, rest: self.rest,
        }
    }
}

impl Machine for Weather {
    fn video(&self) -> Video {
        Video { width: WIDTH, height: HEIGHT, clock: CLOCK, ticks: TICKS }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        self.press(input);
        self.pass();
        if self.changed {
            self.draw();
        }
        // It says nothing.
        let all = self.rest as u64 + self.rate as u64 * TICKS as u64;
        self.rest = (all % CLOCK as u64) as u32;
        sound.resize(sound.len() + (all / CLOCK as u64) as usize, [0; 2]);
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        self.page.line(y, out);
        self.drops.line(self.desk.pictures, y, out);
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
    }

    fn progress(&self) -> &Progress {
        if self.over { &Progress::Over } else { &Progress::Running }
    }

    /// What it shows is of now.
    fn mark(&mut self, _: &mut Vec<u8>) -> bool {
        false
    }

    fn save_state(&mut self) -> Vec<u8> {
        let mut out = state::begin(STATE, 0);
        self.put(&mut out);
        state::finish(out)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let mut r = Reader(state::open(state, STATE, 0)?);
        let new = self.get(&mut r)?;
        if !r.0.is_empty() {
            return Err(Error::State);
        }
        *self = new;
        Ok(())
    }

    fn inside(&mut self) -> &mut dyn Inside {
        self
    }

    fn screen(&self) -> Option<&'static str> {
        Some(page::MODE)
    }

    fn wants(&mut self) -> Option<Wish> {
        if self.asked != Asked::Nothing {
            return None;
        }
        let (asked, wish) = if !self.read {
            (Asked::Notes, Wish::Notes)
        } else if self.desk.screen == Screen::Search && self.desk.entry.layout.is_none() {
            (Asked::Layout, Wish::Layout)
        } else if !self.timed || self.desk.pictures.is_multiple_of(LOOK) {
            (Asked::Time, Wish::Time)
        } else if self.desk.settle == 1 || self.over && self.desk.settle > 0 {
            self.desk.settle = 0;
            (Asked::Note, Wish::Note(self.kept.text()))
        } else {
            (Asked::Call, self.caller.wants()?)
        };
        self.asked = asked;
        Some(wish)
    }

    fn told(&mut self, answer: &Told) {
        match core::mem::replace(&mut self.asked, Asked::Nothing) {
            Asked::Notes => {
                self.read = true;
                // They outlive the states: what is there now holds. Only what was just changed is newer.
                if let Told::Notes(text) = answer
                    && self.desk.settle == 0
                    && !text.is_empty()
                {
                    self.kept = Kept::read(text);
                    self.forecast = Forecast::read(&self.kept.answer).map(Arc::new);
                    self.look_at_clock();
                    self.changed = true;
                }
            }
            Asked::Time => {
                if let Told::Time { now, zone } = answer {
                    let minute = |d: &Desk| (d.now / 60, d.zone);
                    let before = minute(&self.desk);
                    (self.desk.now, self.desk.zone) = (*now, *zone);
                    self.changed |= before != minute(&self.desk);
                    self.look_at_clock();
                }
                self.timed = true;
            }
            Asked::Layout => self.desk.entry.layout = Some(if let Told::Layout(layout) = answer { *layout } else { Default::default() }),
            Asked::Call => self.caller.told(answer),
            Asked::Note | Asked::Nothing => {}
        }
    }

    fn copy(&self) -> Box<dyn Machine> {
        Box::new(self.twin())
    }
}

impl Values for Weather {
    type Chips = Self;
    const FOLDERS: &'static [(&'static str, &'static [Value<Self>])] = &[(
        "weather",
        &[
            Value::words("degrees", |w| w.forecast.as_ref().and_then(|f| f.at(w.now())).map_or("-".to_string(), |n| w.heat(n.heat).to_string())),
            Value::words("place", |w| w.kept.place.as_ref().map_or("-".to_string(), |p| format!("{}, {}", p.name, p.region))),
            Value::words("sky", |w| w.forecast.as_ref().and_then(|f| f.at(w.now())).map_or("-", |n| forecast::sky(n.code).1).to_string()),
            Value::words("trouble", |w| if w.desk.trouble.is_empty() { "-".to_string() } else { w.desk.trouble.clone() }),
            Value::new("view", VIEWS as u16 - 1, |w| w.kept.view as u32, |w, view| {
                w.kept.view = view as u8;
                w.change();
            }),
        ],
    )];
    const MEMORY: usize = 0;

    fn chips(&self) -> &Self {
        self
    }

    fn chips_mut(&mut self) -> &mut Self {
        self
    }

    fn look(&mut self, _: usize, _: &mut [u8]) {}

    fn poke(&mut self, _: usize, _: u8) {}
}

#[cfg(test)]
mod tests;
