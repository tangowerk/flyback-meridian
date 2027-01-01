//! Web radio: stations that send MP3 by HTTP, found by radio-browser.info, in a list of the web, or written by hand. The favourites are the notes of
//! the app, an M3U that every other player reads.

mod picture;
mod search;
mod stream;

use alloc::{boxed::Box, format, string::{String, ToString}, vec, vec::Vec};

use flyback_tune::{BARS, Bar, Spectrum};
use flyback_web::{Station, Url, plain, read_list, write_list};
use search::Search;
use stream::Stream;

use crate::caller::{Caller, State};
use crate::inside::{Value, Values};
use crate::page::{self, CLOCK, Entry, HEIGHT, MICROS, Page, TICKS, Taps, Typed, WIDTH, button};
use crate::state::{self, Reader};
use crate::{Error, Game, Input, Inside, Machine, Progress, Told, Video, Wish, sum};

const STATE: &[u8; 4] = b"RAD1";
/// After a change it is noted, in pictures.
const SETTLED: u16 = 150;
/// As many as the notes have room for, with long names, and so many stations come from a search.
const FAVOURITES: usize = 60;
const FOUND: usize = 80;
/// Questions in a minute: some of the calls that Flyback allows are for the station.
const CALLS: usize = 16;
/// So often in vain, and it was never heard: then it is given up.
const TRIES: u8 = 3;
/// A list may name a list.
const LISTS: u8 = 3;
const LINE: usize = 0;
const QUESTION: usize = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Main,
    Search,
    /// Words, country or address, by `Desk::field`.
    Entry,
    Results,
}

/// A line in the list of the main page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Station(usize),
    Keep,
    Forget,
    Search,
    Address,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Country,
    Words,
    Address,
}

/// One that was found, and what else is known of it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Found {
    station: Station,
    /// Country and bits, and its genres.
    info: String,
    genre: String,
}

#[derive(Clone)]
struct Desk {
    favourites: Vec<Station>,
    /// Of 100.
    volume: u8,
    /// The one that is played, or was last, and whether it is to be.
    station: Option<Station>,
    on: bool,
    title: String,
    trouble: String,
    screen: Screen,
    row: u8,
    field: Field,
    entry: Entry,
    country: String,
    /// What is looked for: names, genres, places.
    words: String,
    found: Vec<Found>,
    /// Microseconds until it is called again, and how often that went wrong.
    wait: u32,
    fails: u8,
    pictures: u32,
    settle: u16,
    taps: Taps,
}

/// A wish on its way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    Nothing,
    Layout,
    Notes,
    Note,
    Call,
}

pub struct Radio {
    /// Of the file it was started with.
    id: u64,
    desk: Desk,
    read: bool,
    asked: Asked,
    caller: Caller<2>,
    search: Option<Search>,
    /// The pictures in which radio-browser.info was asked.
    times: Vec<u32>,
    stream: Stream,
    /// Whether the head of the answer was looked at, and what comes is a list.
    looked: bool,
    list: bool,
    lists: u8,
    /// Since it is on, something was heard; and for so many pictures of this line.
    heard: bool,
    steady: u32,
    spectrum: Box<Spectrum>,
    bars: [Bar; BARS],
    /// What it says of itself.
    says: (String, bool),
    page: Page,
    changed: bool,
    over: bool,
    rate: u32,
    rest: u32,
}

impl Radio {
    pub fn load(game: &Game) -> Result<Self, Error> {
        let mut desk = Desk {
            favourites: Vec::new(), volume: 70, station: None, on: false, title: String::new(), trouble: String::new(), screen: Screen::Main, row: 0, field: Field::Words, entry: Entry::default(), country: String::new(), words: String::new(), found: Vec::new(),
            wait: 0, fails: 0, pictures: 0, settle: 0, taps: Taps::default(),
        };
        if !game.name.is_empty() {
            let list = read_list(game.data());
            match &list[..] {
                [] => return Err(Error::Game("no address of a station in it".to_string())),
                [one] => (desk.station, desk.on) = (Some(one.clone()), true),
                _ => desk.screen = Screen::Results,
            }
            desk.found = list.into_iter().take(FOUND).map(|station| Found { station, info: String::new(), genre: String::new() }).collect();
        }
        let id = if game.name.is_empty() { 0 } else { sum(game.data()) };
        Ok(Self::with(id, desk))
    }

    fn with(id: u64, desk: Desk) -> Self {
        let mut new = Self {
            id, desk, read: false, asked: Asked::Nothing, caller: Caller::default(), search: None, times: Vec::new(), stream: Stream::default(), looked: false, list: false, lists: 0, heard: false, steady: 0, spectrum: Box::new(Spectrum::new()), bars: [Bar::default(); BARS],
            says: Default::default(), page: Page::default(), changed: true, over: false, rate: 0, rest: 0,
        };
        new.says = new.word();
        new.draw();
        new
    }

    fn draw(&mut self) {
        self.changed = false;
        let mut page = core::mem::take(&mut self.page);
        self.paint(&mut page.paint());
        self.page = page;
    }

    fn change(&mut self) {
        (self.desk.settle, self.changed) = (SETTLED, true);
    }

    fn notes(&self) -> String {
        let last = self.desk.station.as_ref().map_or(String::new(), |s| format!("# last {}\n# name {}\n", s.url, s.name));
        write_list(&self.desk.favourites).replacen('\n', &format!("\n# volume {}\n{last}", self.desk.volume), 1)
    }

    fn take_notes(&mut self, text: &str) {
        let value = |name: &str| text.lines().find_map(|l| l.strip_prefix("# ")?.strip_prefix(name)?.strip_prefix(' '));
        let desk = &mut self.desk;
        desk.favourites = read_list(text.as_bytes());
        desk.favourites.truncate(FAVOURITES);
        desk.volume = value("volume").and_then(|v| v.parse().ok()).filter(|v| *v <= 100).unwrap_or(desk.volume);
        if desk.station.is_none() {
            desk.station = value("last").and_then(|u| Url::parse(u).ok()).map(|url| Station { name: plain(value("name").unwrap_or(&url.host), 80), url: url.to_string() });
        }
        if let Some(at) = desk.station.as_ref().filter(|_| desk.screen == Screen::Main).and_then(|s| desk.favourites.iter().position(|f| f.url == s.url)) {
            desk.row = at as u8;
        }
    }

    fn is_kept(&self) -> bool {
        self.desk.station.as_ref().is_some_and(|s| self.desk.favourites.iter().any(|f| f.url == s.url))
    }

    fn rows(&self) -> Vec<Row> {
        let mut rows: Vec<Row> = (0..self.desk.favourites.len()).map(Row::Station).collect();
        if self.desk.station.is_some() {
            if self.is_kept() {
                rows.push(Row::Forget);
            } else if rows.len() < FAVOURITES {
                rows.push(Row::Keep);
            }
        }
        rows.extend([Row::Search, Row::Address]);
        rows
    }

    /// From its beginning, as if it was never on.
    fn switch_on(&mut self, station: Station) {
        self.desk.station = Some(station);
        self.desk.on = true;
        self.desk.title.clear();
        self.desk.trouble.clear();
        (self.stream, self.heard, self.lists, self.desk.fails, self.desk.wait) = (Stream::default(), false, 0, 0, 0);
        self.caller.stop(LINE);
        self.change();
    }

    /// A new one, on the main page: the line where it can be kept is chosen.
    fn show_and_play(&mut self, station: Station) {
        let at = self.desk.favourites.iter().position(|f| f.url == station.url);
        self.switch_on(station);
        self.desk.screen = Screen::Main;
        self.desk.row = at.unwrap_or(self.desk.favourites.len()) as u8;
    }

    fn switch_off(&mut self) {
        self.desk.on = false;
        self.desk.title.clear();
        self.stream = Stream::default();
        self.caller.stop(LINE);
        self.changed = true;
    }

    /// The line is gone, or never came about.
    fn lost(&mut self, why: String) {
        self.caller.stop(LINE);
        let desk = &mut self.desk;
        desk.fails = desk.fails.saturating_add(1);
        desk.trouble = why;
        if !self.heard && desk.fails >= TRIES || self.stream.is_junk() {
            return self.switch_off();
        }
        desk.wait = 1_000_000 << (desk.fails - 1).min(4);
        self.changed = true;
    }

    /// Everything about the line to the station, one step.
    fn listen(&mut self) {
        let Some(station) = self.desk.station.as_ref().filter(|_| self.desk.on) else { return };
        if self.caller.at(LINE).is_none() {
            self.desk.wait = self.desk.wait.saturating_sub(MICROS);
            if self.desk.wait > 0 {
                return;
            }
            match Url::parse(&station.url) {
                Ok(url) => {
                    self.caller.stream(LINE, url, "Icy-MetaData: 1\r\n", 128 << 10);
                    (self.looked, self.list, self.steady) = (false, false, 0);
                }
                Err(why) => return self.fail(why),
            }
        }
        let Some(get) = self.caller.at(LINE) else { return };
        if !self.looked && let Some(head) = get.head() {
            self.looked = true;
            let kind = head.get("content-type").unwrap_or("").to_ascii_lowercase();
            let url = station.url.to_ascii_lowercase();
            self.list = ["mpegurl", "scpls", "pls+xml"].iter().any(|k| kind.contains(k)) || !kind.starts_with("audio/mp") && [".m3u", ".pls", ".m3u8"].iter().any(|e| url.split('?').next().unwrap_or("").ends_with(e));
            if !(200..300).contains(&head.status) && !(300..400).contains(&head.status) {
                let why = if head.status == 404 { "this station isn't there any more".to_string() } else { format!("the server says no ({})", head.status) };
                return self.lost(why);
            }
            if let Some(what) = ["aac", "ogg", "opus", "flac", "video", "html"].iter().find(|k| kind.contains(*k)).filter(|_| !self.list) {
                return self.fail(&if *what == "html" { "that is a page, not a station".to_string() } else { format!("it sends {}, only MP3 can be played", what.to_uppercase()) });
            }
            self.stream.connected(head.get("icy-metaint"));
            // One that was written by hand gets the name it gives itself.
            let name = head.get("icy-name").map(|n| plain(n, 80)).filter(|n| !n.is_empty());
            if let (Some(name), Some(s)) = (name, &mut self.desk.station)
                && Url::parse(&s.url).is_ok_and(|u| u.host == s.name)
            {
                s.name = name;
            }
            self.changed = true;
        }
        let over = match &get.state {
            State::Done => Some("the station hung up".to_string()),
            State::Failed(why) => Some(why.clone()),
            _ => None,
        };
        if self.list {
            if over.is_some() || get.body.len() >= 64 << 10 {
                let first = if get.body.windows(7).any(|w| w == b"#EXT-X-") { None } else { read_list(&get.body).into_iter().next() };
                self.caller.stop(LINE);
                self.lists += 1;
                match (first, &mut self.desk.station) {
                    (Some(first), Some(station)) if self.lists <= LISTS => station.url = first.url,
                    _ => self.fail("there is no station in this list that can be played"),
                }
            }
            return;
        }
        if self.looked && !get.body.is_empty() && self.stream.has_room() {
            let data = core::mem::take(&mut get.body);
            if let Some(title) = self.stream.add(&data).filter(|t| *t != self.desk.title) {
                (self.desk.title, self.changed) = (title, true);
            }
        }
        if let Some(why) = over && self.caller.at(LINE).is_some_and(|g| g.body.is_empty()) {
            return self.lost(why);
        }
        if self.stream.is_junk() {
            return self.fail("it sends something else than MP3");
        }
        if self.stream.plays {
            (self.heard, self.steady) = (true, self.steady + 1);
            if self.steady == 500 {
                self.desk.fails = 0;
                self.desk.trouble.clear();
            }
        }
    }

    /// Trying again is of no use.
    fn fail(&mut self, why: &str) {
        self.switch_off();
        self.desk.trouble = why.to_string();
    }

    /// What it does right now, and whether that is something to worry about.
    fn word(&mut self) -> (String, bool) {
        if !self.desk.on {
            return if self.desk.trouble.is_empty() { ("Off".to_string(), false) } else { (self.desk.trouble.clone(), true) };
        }
        let gaps = match self.stream.gaps {
            0 => String::new(),
            1 => ", 1 gap".to_string(),
            n => format!(", {n} gaps"),
        };
        let state = self.caller.at(LINE).map(|g| &g.state);
        if self.stream.plays {
            return match state {
                None => (format!("Playing what is left: {}", self.desk.trouble), true),
                _ => (format!("Playing, {} kbit/s{gaps}", (self.stream.kbits + 0.5) as u32), !gaps.is_empty()),
            };
        }
        match state {
            None if self.desk.wait > 0 => (format!("{}. Again in {} s", self.desk.trouble, self.desk.wait.div_ceil(1_000_000)), true),
            Some(State::Asks) => ("Waiting for your answer".to_string(), true),
            _ if self.stream.gaps > 0 => (format!("Too slow, filling up{gaps}"), true),
            _ if self.looked => ("Filling up".to_string(), false),
            _ => ("Calling".to_string(), false),
        }
    }

    /// The questions to radio-browser.info, one after the other.
    fn seek(&mut self) {
        let Some(search) = &mut self.search else { return };
        match search.read() {
            Some(true) => return,
            Some(false) => return self.give_up("the server sends rubbish".to_string()),
            None => {}
        }
        if self.caller.at(QUESTION).is_none() {
            // The station needs calls, too, and there are only so many in a minute.
            let now = self.desk.pictures;
            self.times.retain(|t| now.wrapping_sub(*t) < 60_000_000 / MICROS);
            if self.times.len() >= CALLS {
                return;
            }
            let Some(url) = search.next() else { return self.show_found() };
            match Url::parse(&url) {
                Ok(url) => self.caller.get(QUESTION, url, "", 256 << 10, true),
                Err(why) => return self.give_up(why.to_string()),
            }
            self.times.push(now);
            self.changed = true;
        }
        let Some(get) = self.caller.take(QUESTION) else { return };
        self.changed = true;
        if let State::Failed(why) = get.state {
            return self.give_up(why);
        }
        if let Some(search) = &mut self.search {
            search.answered(get.body);
        }
    }

    /// The others would only fail as well. What was found before is good.
    fn give_up(&mut self, why: String) {
        if self.search.as_ref().is_some_and(|s| s.count() > 0) {
            return self.show_found();
        }
        self.search = None;
        self.desk.trouble = why;
    }

    fn show_found(&mut self) {
        let Some(search) = self.search.take() else { return };
        self.changed = true;
        self.desk.found = search.found(FOUND);
        if self.desk.found.is_empty() {
            let country = if self.desk.country.is_empty() { "" } else { ", or any country" };
            self.desk.trouble = format!("No station like this. Try fewer words, or a genre in English, like news or 80s{country}.");
        } else {
            (self.desk.screen, self.desk.row) = (Screen::Results, 0);
        }
    }

    fn search(&mut self) {
        self.stop_search();
        (self.desk.screen, self.desk.row) = (Screen::Search, 2);
        self.desk.trouble.clear();
        self.search = Some(Search::new(&self.desk.words, &self.desk.country));
        self.changed = true;
    }

    fn stop_search(&mut self) {
        self.caller.stop(QUESTION);
        self.search = None;
    }

    fn write(&mut self, field: Field) {
        self.stop_search();
        let desk = &mut self.desk;
        let text = match field {
            Field::Country => &desk.country,
            Field::Words => &desk.words,
            Field::Address => "",
        };
        // Nobody is to be led away while they write.
        (desk.entry, desk.field, desk.screen) = (Entry { text: text.into(), ..Entry::default() }, field, Screen::Entry);
        desk.trouble.clear();
    }

    fn press(&mut self, input: &Input) {
        use button::*;
        let (new, down) = self.desk.taps.press(input);
        let has = |b: u16| new & b != 0;
        if self.desk.screen == Screen::Entry {
            let typed = self.desk.entry.press(new, &down, &input.keys);
            self.changed |= typed != Typed::Nothing;
            let text = self.desk.entry.text.clone();
            match (typed, self.desk.field) {
                (Typed::Close, Field::Address) => self.desk.screen = Screen::Main,
                (Typed::Close, field) => {
                    // Whoever has deleted all of it wants none.
                    if field == Field::Country && text.is_empty() {
                        self.desk.country.clear();
                    }
                    self.desk.screen = Screen::Search;
                }
                (Typed::Done, Field::Address) => match Url::parse(&text) {
                    Ok(url) => {
                        self.show_and_play(Station { name: url.host.clone(), url: url.to_string() });
                    }
                    Err(why) => self.desk.trouble = why.to_string(),
                },
                (Typed::Done, field) => {
                    *(if field == Field::Words { &mut self.desk.words } else { &mut self.desk.country }) = text;
                    if self.desk.words.is_empty() { (self.desk.screen, self.desk.row) = (Screen::Search, 0) } else { self.search() }
                }
                _ => {}
            }
            return;
        }
        if new == 0 {
            return;
        }
        self.changed = true;
        let rows = self.rows();
        let count = match self.desk.screen {
            Screen::Main => rows.len(),
            Screen::Search => 3,
            _ => self.desk.found.len(),
        }.max(1) as u8;
        let row = self.desk.row.min(count - 1);
        self.desk.row = if has(UP) { (row + count - 1) % count } else if has(DOWN) { (row + 1) % count } else if has(FORTH) { (row + 5).min(count - 1) } else if has(BACK) { row.saturating_sub(5) } else { row };
        if has(SPACE) {
            match self.desk.station.clone() {
                Some(_) if self.desk.on => self.switch_off(),
                Some(station) => self.switch_on(station),
                None => {}
            }
        }
        let main = self.desk.screen == Screen::Main;
        if has(LOUDER) || has(SOFTER) || main && has(LEFT | RIGHT) {
            let volume = self.desk.volume;
            self.desk.volume = if has(LOUDER | RIGHT) { (volume + 5).min(100) } else { volume.saturating_sub(5) };
            self.change();
        }
        match self.desk.screen {
            Screen::Main => {
                self.over |= has(END);
                if !has(OK) {
                    return;
                }
                match rows.get(self.desk.row as usize) {
                    Some(Row::Station(i)) => {
                        let station = self.desk.favourites[*i].clone();
                        if self.desk.on && self.desk.station.as_ref().is_some_and(|s| s.url == station.url) { self.switch_off() } else { self.switch_on(station) }
                    }
                    Some(Row::Keep) => {
                        let desk = &mut self.desk;
                        desk.favourites.extend(desk.station.clone());
                        desk.row = desk.favourites.len() as u8 - 1;
                        self.change();
                    }
                    Some(Row::Forget) => {
                        let desk = &mut self.desk;
                        let url = desk.station.as_ref().map(|s| s.url.clone());
                        desk.favourites.retain(|f| Some(&f.url) != url.as_ref());
                        desk.row = desk.favourites.len() as u8;
                        self.change();
                    }
                    Some(Row::Search) => {
                        (self.desk.screen, self.desk.row) = (Screen::Search, if self.desk.words.is_empty() { 0 } else { 2 });
                        self.desk.trouble.clear();
                    }
                    _ => self.write(Field::Address),
                }
            }
            Screen::Search => {
                if has(CLOSE | END) {
                    self.stop_search();
                    (self.desk.screen, self.desk.row) = (Screen::Main, 0);
                } else if has(OK) {
                    match self.desk.row {
                        0 => self.write(Field::Words),
                        1 => self.write(Field::Country),
                        _ => self.search(),
                    }
                }
            }
            Screen::Results => {
                if has(CLOSE | END) {
                    (self.desk.screen, self.desk.row) = if self.desk.words.is_empty() && self.desk.country.is_empty() { (Screen::Main, 0) } else { (Screen::Search, 2) };
                } else if has(OK)
                    && let Some(found) = self.desk.found.get(self.desk.row as usize).cloned()
                {
                    self.show_and_play(found.station);
                }
            }
            Screen::Entry => {}
        }
    }

    fn hear(&mut self, count: usize, sound: &mut Vec<[i16; 2]>) {
        let mut mixed = vec![[0.0; 2]; count];
        if self.desk.on {
            // While it is called again only what is here can be played.
            let last = self.caller.at(LINE).is_none();
            self.stream.play(&mut mixed, self.rate, last);
        }
        // The ear hears powers.
        let volume = (self.desk.volume as f32 / 100.0) * (self.desk.volume as f32 / 100.0) * 32767.0;
        for sample in mixed {
            let sample = sample.map(|s| (s * volume).clamp(-32768.0, 32767.0) as i16);
            self.spectrum.push(sample);
            sound.push(sample);
        }
    }

    fn put(&self, out: &mut Vec<u8>) {
        let desk = &self.desk;
        let mut text = |t: &str| {
            out.extend((t.len() as u32).to_le_bytes());
            out.extend(t.as_bytes());
        };
        let station = desk.station.as_ref().map(|s| format!("{}\n{}", s.name, s.url)).unwrap_or_default();
        let found: String = desk.found.iter().map(|f| format!("{}\t{}\t{}\t{}\n", f.station.name, f.station.url, f.info, f.genre)).collect();
        [&write_list(&desk.favourites), &station, &desk.title, &desk.trouble, &desk.entry.text, &desk.country, &desk.words, &found].into_iter().for_each(|t| text(t));
        out.extend([desk.volume, desk.on as u8, desk.screen as u8, desk.row, desk.field as u8, desk.entry.at.0, desk.entry.at.1, desk.entry.typed as u8, desk.fails]);
        [desk.wait, desk.pictures, self.rest].iter().for_each(|n| out.extend(n.to_le_bytes()));
        [desk.settle, desk.taps.held, desk.taps.since].iter().for_each(|n| out.extend(n.to_le_bytes()));
        desk.taps.keys.iter().for_each(|n| out.extend(n.to_le_bytes()));
    }

    fn get(&self, r: &mut Reader) -> Result<Self, Error> {
        fn text(r: &mut Reader) -> Result<String, Error> {
            let n = r.number()? as usize;
            String::from_utf8(r.take(n)?.to_vec()).map_err(|_| Error::State)
        }
        fn short(r: &mut Reader) -> Result<u16, Error> {
            Ok(u16::from_le_bytes([r.byte()?, r.byte()?]))
        }
        let station = |name: &str, url: &str| Url::parse(url).ok().map(|url| Station { name: plain(name, 80), url: url.to_string() });
        let mut desk = self.desk.clone();
        desk.favourites = read_list(text(r)?.as_bytes());
        desk.favourites.truncate(FAVOURITES);
        desk.station = text(r)?.split_once('\n').and_then(|(name, url)| station(name, url));
        for t in [&mut desk.title, &mut desk.trouble, &mut desk.entry.text, &mut desk.country, &mut desk.words] {
            *t = text(r)?;
        }
        desk.found = text(r)?.lines().take(FOUND).filter_map(|l| {
            let mut parts = l.split('\t');
            Some(Found { station: station(parts.next()?, parts.next()?)?, info: plain(parts.next()?, 30), genre: plain(parts.next().unwrap_or(""), 40) })
        }).collect();
        desk.volume = r.byte()?.min(100);
        desk.on = r.byte()? != 0;
        desk.screen = [Screen::Main, Screen::Search, Screen::Entry, Screen::Results][r.byte()? as usize % 4];
        desk.row = r.byte()?;
        desk.field = [Field::Country, Field::Words, Field::Address][r.byte()? as usize % 3];
        desk.entry.at = (r.byte()? % 10, r.byte()? % 6);
        if desk.entry.at.1 == 5 {
            desk.entry.at.0 %= 3;
        }
        desk.entry.typed = r.byte()? != 0;
        desk.fails = r.byte()?;
        desk.wait = r.number()?.min(16_000_000);
        desk.pictures = r.number()?;
        let rest = r.number()? % CLOCK;
        desk.settle = short(r)?;
        (desk.taps.held, desk.taps.since) = (short(r)?, short(r)?);
        for word in &mut desk.taps.keys {
            *word = r.number()?;
        }
        let mut new = Self::with(self.id, desk);
        (new.rate, new.rest) = (self.rate, rest);
        Ok(new)
    }

    /// Without the sound that waits: whoever goes on from here calls anew.
    fn twin(&self) -> Self {
        let mut new = Self::with(self.id, self.desk.clone());
        (new.read, new.over, new.rate, new.rest, new.bars, new.page, new.says) = (self.read, self.over, self.rate, self.rest, self.bars, self.page.clone(), self.says.clone());
        new.changed = self.changed;
        new
    }
}

impl Machine for Radio {
    fn video(&self) -> Video {
        Video { width: WIDTH, height: HEIGHT, clock: CLOCK, ticks: TICKS }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        self.desk.pictures = self.desk.pictures.wrapping_add(1);
        self.desk.settle = self.desk.settle.saturating_sub(1);
        self.press(input);
        self.caller.pass(MICROS / 1000);
        // Before the notes are read nobody knows what was set.
        if self.read {
            self.listen();
        }
        self.seek();
        let all = self.rest as u64 + self.rate as u64 * TICKS as u64;
        self.rest = (all % CLOCK as u64) as u32;
        if self.rate > 0 {
            self.hear((all / CLOCK as u64) as usize, sound);
            self.bars = self.spectrum.look();
        }
        let says = self.word();
        if says != self.says {
            (self.says, self.changed) = (says, true);
        }
        if self.changed {
            self.draw();
        }
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        self.page.line(y, out);
        self.moving(y as i32, out);
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
    }

    fn progress(&self) -> &Progress {
        if self.over { &Progress::Over } else { &Progress::Running }
    }

    /// What was sent is over.
    fn mark(&mut self, _: &mut Vec<u8>) -> bool {
        false
    }

    fn save_state(&mut self) -> Vec<u8> {
        let mut out = state::begin(STATE, self.id);
        self.put(&mut out);
        state::finish(out)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let mut r = Reader(state::open(state, STATE, self.id)?);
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
        } else if self.desk.screen == Screen::Entry && self.desk.entry.layout.is_none() {
            (Asked::Layout, Wish::Layout)
        } else if self.desk.settle == 1 || self.over && self.desk.settle > 0 {
            self.desk.settle = 0;
            (Asked::Note, Wish::Note(self.notes()))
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
                // They outlive the states. Only what was just changed is newer.
                if let Told::Notes(text) = answer
                    && self.desk.settle == 0
                    && !text.is_empty()
                {
                    self.take_notes(text);
                    self.changed = true;
                }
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

impl Values for Radio {
    type Chips = Self;
    const FOLDERS: &'static [(&'static str, &'static [Value<Self>])] = &[(
        "radio",
        &[
            Value::fixed("buffer", |r| (r.stream.seconds() * 1000.0) as u32),
            Value::fixed("gaps", |r| r.stream.gaps),
            // As the player has it. Nobody knows when it ends.
            Value::words("now", |r| {
                let name = if r.desk.title.is_empty() { r.desk.station.as_ref().map_or("", |s| &s.name) } else { &r.desk.title };
                format!("{} 0 0 {name}", r.desk.on as u8)
            }),
            Value::new("on", 1, |r| r.desk.on as u32, |r, on| match r.desk.station.clone() {
                Some(station) if on != 0 && !r.desk.on => r.switch_on(station),
                _ if on == 0 => r.switch_off(),
                _ => {}
            }),
            Value::words("says", |r| r.says.0.clone()),
            Value::words("station", |r| r.desk.station.as_ref().map_or("-".to_string(), |s| s.name.clone())),
            Value::words("title", |r| if r.desk.title.is_empty() { "-".to_string() } else { r.desk.title.clone() }),
            Value::new("volume", 100, |r| r.desk.volume as u32, |r, volume| {
                r.desk.volume = volume as u8;
                r.change();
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
