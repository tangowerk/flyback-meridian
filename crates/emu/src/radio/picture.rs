//! What is seen of it.

use luneo_beam_tune::BARS;

use super::stream::LIMIT;
use super::{Field, Radio, Row, Screen, State};
use crate::page::{AMBER, GREY, HUGE, LARGE, LEFT, Paint, RIGHT, SMALL, TALL, WHITE, cut, mix, wrap};

const DARK: u32 = 0x04_0810;
/// The bars of the sound: the line they stand on and how high they are, and the bar of what waits.
const GROUND: i32 = 154;
const HIGH: i32 = 44;
const WAITS: (i32, i32) = (98, 5);

impl Radio {
    /// What is another one in every picture, over the page.
    pub(super) fn moving(&self, y: i32, out: &mut [u32]) {
        if self.desk.screen != Screen::Main {
            return;
        }
        if (GROUND - HIGH..GROUND).contains(&y) {
            const STEP: i32 = (RIGHT - LEFT) / BARS as i32;
            let up = GROUND - y;
            for (i, bar) in (0..).zip(&self.bars) {
                let x = LEFT + i * STEP;
                let (now, peak) = (bar.now as i32 * HIGH / 255, bar.peak as i32 * HIGH / 255);
                let colour = if up <= now { mix(0x30_80E0, AMBER, (up * 256 / HIGH) as u32) } else if peak > 1 && (up == peak || up == peak - 1) { WHITE } else { continue };
                out[x as usize..(x + STEP - 5) as usize].fill(colour);
            }
        }
        if (WAITS.0..WAITS.0 + WAITS.1).contains(&y) && self.desk.on {
            // Ten seconds are all of it.
            let part = (self.stream.seconds() / 10.0).clamp(0.0, 1.0);
            let wide = if self.stream.has_room() { (part * (RIGHT - LEFT) as f32) as usize } else { (RIGHT - LEFT) as usize };
            out[LEFT as usize..LEFT as usize + wide].fill(if self.stream.plays { 0x50_A0E0 } else { AMBER });
        }
        const _: () = assert!(LIMIT > 0);
    }

    pub(super) fn paint(&mut self, p: &mut Paint) {
        p.sky(0x10_0C28, 0x28_1C48);
        match self.desk.screen {
            Screen::Main => self.main(p),
            Screen::Search => self.form(p),
            Screen::Results => self.results(p),
            Screen::Entry => {
                let label = match self.desk.field {
                    Field::Words => "What are you looking for?",
                    Field::Country => "Only this country: Germany, or DE",
                    Field::Address => "The address of a station",
                };
                self.desk.entry.paint(p, 20, &cut(label, 39));
                let (text, colour) = match self.desk.field {
                    _ if !self.desk.trouble.is_empty() => (&self.desk.trouble[..], AMBER),
                    // Before anything goes there.
                    Field::Words => ("Names, genres, places: jazz berlin, 80s. radio-browser.info gets it, and your address", GREY),
                    Field::Country => ("Nothing here: all countries", GREY),
                    Field::Address => ("", GREY),
                };
                for (i, line) in (0..).zip(wrap(text, 39)).take(3) {
                    p.text(LEFT, 201 + i * 11, SMALL, colour, &line);
                }
            }
        }
    }

    /// Lines to choose from, with the chosen one always in sight.
    fn list<'a>(&self, p: &mut Paint, top: i32, seen: usize, high: i32, count: usize, line: impl Fn(usize) -> (alloc::borrow::Cow<'a, str>, alloc::string::String, bool)) {
        let row = (self.desk.row as usize).min(count.saturating_sub(1));
        let first = row.saturating_sub(seen / 2).min(count.saturating_sub(seen));
        for (place, i) in (0..).zip(first..count.min(first + seen)) {
            let y = top + place * high;
            let (name, more, plays) = line(i);
            let on = i == row;
            p.glass(LEFT - 12, y, RIGHT - LEFT + 24, high - 2, if on { AMBER } else { DARK }, if on { 256 } else { 130 });
            let dots = (high - 2 - 8 * TALL.1) / 2;
            let room = 39 - if more.is_empty() { 0 } else { more.chars().count() + 1 };
            p.short(LEFT, y + dots, TALL, if on { DARK } else if plays { AMBER } else { WHITE }, &name, room);
            p.right(RIGHT, y + (high - 2 - 8) / 2, SMALL, if on { DARK } else { GREY }, &more);
        }
        // There is more above and below.
        if first > 0 {
            p.right(RIGHT, top - 9, SMALL, GREY, "↑");
        }
        if first + seen < count {
            p.right(RIGHT, top + seen as i32 * high - 1, SMALL, GREY, "↓");
        }
    }

    fn main(&self, p: &mut Paint) {
        let desk = &self.desk;
        match &desk.station {
            Some(station) if station.name.chars().count() <= 26 => p.text(LEFT, 20, LARGE, AMBER, &station.name),
            Some(station) => p.short(LEFT, 20, TALL, AMBER, &station.name, 39),
            None => p.text(LEFT, 20, HUGE, AMBER, "Web radio"),
        }
        for (i, line) in (0..).zip(wrap(&desk.title, 39)).take(2) {
            p.text(LEFT, 44 + i * 18, TALL, WHITE, &line);
        }
        let volume = alloc::format!("Volume {}", desk.volume);
        p.right(RIGHT, 84, SMALL, GREY, &volume);
        p.short(LEFT, 84, SMALL, if self.says.1 { AMBER } else { GREY }, &self.says.0, 38 - volume.len());
        p.bar(LEFT, WAITS.0, RIGHT - LEFT, WAITS.1, 0x30_2848);
        let rows = self.rows();
        self.list(p, 164, 4, 23, rows.len(), |i| match rows[i] {
            Row::Station(i) => {
                let station = &desk.favourites[i];
                let plays = desk.on && desk.station.as_ref().is_some_and(|s| s.url == station.url);
                ((&station.name).into(), if plays { "on".into() } else { Default::default() }, plays)
            }
            Row::Keep => ("Keep this station".into(), Default::default(), false),
            Row::Forget => ("Forget this station".into(), Default::default(), false),
            Row::Search => ("Search for stations".into(), Default::default(), false),
            Row::Address => ("Write an address".into(), Default::default(), false),
        });
        p.text(LEFT, 263, SMALL, GREY, "OK on and off  ← → volume");
    }

    fn form(&mut self, p: &mut Paint) {
        p.text(LEFT, 26, HUGE, AMBER, "Search");
        let any = |t: &str| if t.is_empty() { "any".into() } else { cut(t, 15) };
        let rows = [("Look for", any(&self.desk.words)), ("Country", any(&self.desk.country)), ("Search", Default::default())];
        for (i, (name, value)) in (0..).zip(rows) {
            let y = 66 + i * 32;
            let on = self.desk.row as i32 == i;
            p.glass(LEFT - 12, y, RIGHT - LEFT + 24, 28, if on { AMBER } else { DARK }, if on { 256 } else { 130 });
            p.text(LEFT, y + 6, LARGE, if on { DARK } else { WHITE }, name);
            p.right(RIGHT, y + 6, LARGE, if on { DARK } else { AMBER }, &value);
        }
        let (text, colour) = match self.caller.at(super::QUESTION).map(|g| &g.state) {
            Some(State::Asks) => ("Waiting for your answer", AMBER),
            Some(_) => ("Looking for stations", WHITE),
            // So many questions were asked that the next has to wait.
            None if self.search.is_some() => ("One moment", WHITE),
            None => (&self.desk.trouble[..], AMBER),
        };
        for (i, line) in (0..).zip(wrap(text, 39)).take(3) {
            p.text(LEFT, 170 + i * 18, TALL, colour, &line);
        }
        p.text(LEFT, 230, SMALL, GREY, "By radio-browser.info, which gets what");
        p.text(LEFT, 243, SMALL, GREY, "you look for and your address.");
    }

    fn results(&self, p: &mut Paint) {
        p.text(LEFT, 20, LARGE, AMBER, "Stations");
        p.right(RIGHT, 24, SMALL, GREY, &alloc::format!("{} of {}", (self.desk.row as usize + 1).min(self.desk.found.len()), self.desk.found.len()));
        let found = &self.desk.found;
        // Of a file nothing else is known.
        if found.iter().all(|f| f.info.is_empty() && f.genre.is_empty()) {
            return self.list(p, 50, 9, 24, found.len(), |i| ((&found[i].station.name).into(), Default::default(), false));
        }
        const SEEN: usize = 7;
        let row = (self.desk.row as usize).min(found.len().saturating_sub(1));
        let first = row.saturating_sub(SEEN / 2).min(found.len().saturating_sub(SEEN));
        for (place, (i, f)) in (0..).zip(found.iter().enumerate().skip(first).take(SEEN)) {
            let (y, on) = (48 + place * 30, i == row);
            p.glass(LEFT - 12, y, RIGHT - LEFT + 24, 28, if on { AMBER } else { DARK }, if on { 256 } else { 130 });
            p.short(LEFT, y + 2, TALL, if on { DARK } else { WHITE }, &f.station.name, 39);
            let small = if on { DARK } else { GREY };
            p.short(LEFT, y + 19, SMALL, small, &f.genre, 38 - f.info.chars().count().min(30));
            p.right(RIGHT, y + 19, SMALL, small, &f.info);
        }
        if first > 0 {
            p.right(RIGHT, 38, SMALL, GREY, "↑");
        }
        if first + SEEN < found.len() {
            p.right(RIGHT, 259, SMALL, GREY, "↓");
        }
    }
}
