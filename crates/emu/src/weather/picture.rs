//! What is seen of it.

use alloc::{format, string::{String, ToString}, vec::Vec};

use super::forecast::{DAY, Forecast, HOUR, Now, Sky, compass, sky};
use super::{Screen, State, Weather};
use crate::page::{AMBER, BLUE, GREY, HUGE, LARGE, LEFT, Paint, RIGHT, SMALL, TALL, WHITE, WIDE, WIDTH, cut, mix, wrap};

const DAYS: [&str; 7] = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"];
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
/// Whoever made it wants to be named.
const THANKS: [&str; 2] = ["Data by Open-Meteo.com", "Open-Meteo.com"];
const DARK: u32 = 0x04_0810;

/// Rain or snow that falls from a cloud, computed anew for every line.
#[derive(Clone, Default)]
pub struct Drops {
    /// Left, top, width and height in pixels and lines; and how many.
    place: (i32, i32, i32, i32),
    count: u32,
    snow: bool,
}

impl Drops {
    pub fn line(&self, picture: u32, y: usize, out: &mut [u32]) {
        let (left, top, width, height) = self.place;
        let y = y as i32 - top;
        if self.count == 0 || !(0..height).contains(&y) {
            return;
        }
        for i in 0..self.count {
            let hash = (i + 1).wrapping_mul(2_654_435_761);
            let speed = if self.snow { 10 + (hash >> 28) } else { 38 + (hash >> 27) };
            // Sixteenths of a line; each falls through again and again.
            let long = if self.snow { 3 } else { 7 };
            let way = height + long;
            let at = ((picture * speed / 16 + (hash >> 8) % way as u32) % way as u32) as i32;
            let Some(row) = Some(y - (at - long)).filter(|r| (0..long).contains(r)) else { continue };
            // Evenly side by side, and a little to the left on the way down.
            let mut x = left + (i as i32 * 2 + 1) * width / (self.count as i32 * 2) + (hash >> 20) as i32 % 7 - y / 2;
            if self.snow {
                x += y / 2 + if (at / 8) % 2 == 0 { at % 8 } else { 8 - at % 8 } / 2;
            }
            // It comes out of the cloud and goes before the ground.
            let light = (y * 40).min((height - y) * 24).clamp(0, 230) as u32;
            let (x, wide) = if self.snow { if row == 1 { (x - 1, 6) } else { (x, 4) } } else { (x, 3) };
            for p in x.max(0)..(x + wide).min(out.len() as i32) {
                out[p as usize] = mix(out[p as usize], if self.snow { WHITE } else { BLUE }, light);
            }
        }
    }
}

/// `size`: to each side, in lines. Around this place.
fn symbol(p: &mut Paint, x: f32, y: f32, size: f32, sky: Sky, day: bool) {
    const SUN: u32 = 0xFF_C830;
    const MOON: u32 = 0xF0_E8C8;
    let light = |p: &mut Paint, x: f32, y: f32, r: f32| {
        if day {
            p.glow(x, y, r * 2.6, SUN, 120);
            for (dx, dy) in [(1.0, 0.0), (0.707, 0.707), (0.0, 1.0), (-0.707, 0.707), (-1.0, 0.0), (-0.707, -0.707), (0.0, -1.0), (0.707, -0.707f32)] {
                p.stroke(&[(x + dx * r * 1.4, y + dy * r * 1.4), (x + dx * r * 1.75, y + dy * r * 1.75)], (r * 0.13).max(0.7), SUN);
            }
            p.disc(x, y, r, SUN);
        } else {
            p.glow(x, y, r * 2.4, MOON, 70);
            p.crescent(x, y, r * 1.2, MOON);
        }
    };
    let (white, grey, dark) = ((0xFF_FFFF, 0xB8_C4D8), (0xC8_D0DC, 0x80_8CA0), (0x90_98AC, 0x50_586C));
    let cloud = |p: &mut Paint, dx: f32, dy: f32, part: f32, (top, bottom): (u32, u32)| p.cloud(x + dx * size, y + dy * size, size * part, top, bottom);
    match sky {
        Sky::Clear => light(p, x, y, size * 0.5),
        Sky::Fair => {
            light(p, x - 0.05 * size, y - 0.05 * size, size * 0.46);
            cloud(p, 0.42, 0.42, 0.5, white);
        }
        Sky::Cloudy => {
            light(p, x - 0.3 * size, y - 0.3 * size, size * 0.4);
            cloud(p, 0.14, 0.2, 0.8, white);
        }
        Sky::Overcast => {
            cloud(p, 0.3, -0.25, 0.62, dark);
            cloud(p, -0.1, 0.12, 0.85, grey);
        }
        Sky::Fog => {
            cloud(p, 0.0, -0.3, 0.75, grey);
            for (i, (from, to)) in [(-0.8, 0.5), (-0.5, 0.85), (-0.75, 0.6)].into_iter().enumerate() {
                let y = y + (0.3 + i as f32 * 0.25) * size;
                p.stroke(&[(x + from * size, y), (x + to * size, y)], (size * 0.06).max(0.8), 0xC0_C8D0);
            }
        }
        Sky::Drizzle | Sky::Rain => {
            cloud(p, 0.0, -0.22, 0.85, if sky == Sky::Rain { dark } else { grey });
            let drops: &[f32] = if sky == Sky::Rain { &[-0.5, -0.1, 0.3, 0.68] } else { &[-0.35, 0.3] };
            for dx in drops {
                let (x, y) = (x + dx * size, y + 0.5 * size);
                p.stroke(&[(x, y), (x - 0.12 * size, y + 0.32 * size)], (size * 0.06).max(0.8), BLUE);
            }
        }
        Sky::Snow => {
            cloud(p, 0.0, -0.22, 0.85, grey);
            for (dx, dy) in [(-0.5, 0.5), (-0.05, 0.72), (0.42, 0.48), (0.75, 0.75)] {
                p.disc(x + dx * size, y + dy * size, (size * 0.1).max(1.1), WHITE);
            }
        }
        Sky::Thunder => {
            cloud(p, 0.0, -0.25, 0.88, dark);
            let at = |dx: f32, dy: f32| (x + dx * size, y + dy * size);
            p.stroke(&[at(0.12, 0.1), at(-0.16, 0.5), at(0.14, 0.5), at(-0.1, 0.92)], (size * 0.08).max(0.9), 0xFF_E040);
        }
    }
}

/// The light outside.
fn colours(now: Option<&Now>) -> (u32, u32) {
    let Some(now) = now else { return (0x0A_1430, 0x20_3860) };
    let (sky, _) = sky(now.code);
    match (now.day, sky) {
        (false, Sky::Clear | Sky::Fair | Sky::Cloudy) => (0x04_0818, 0x18_2450),
        (false, Sky::Thunder) => (0x08_0814, 0x28_2440),
        (false, _) => (0x08_0C18, 0x20_2838),
        (_, Sky::Clear | Sky::Fair) => (0x10_4090, 0x48_88C0),
        (_, Sky::Cloudy) => (0x1C_4480, 0x50_80A8),
        (_, Sky::Snow) => (0x30_4058, 0x68_7C98),
        (_, Sky::Thunder) => (0x14_1828, 0x38_3C58),
        _ => (0x20_2C3C, 0x48_5870),
    }
}

fn weekday(time: u64) -> &'static str {
    DAYS[(time / DAY % 7) as usize]
}

fn here(time: u64, zone: i32) -> u64 {
    time.saturating_add_signed(zone as i64)
}

impl Weather {
    /// A temperature as it is said here.
    pub(super) fn heat(&self, celsius: f32) -> i32 {
        let v = if self.kept.fahrenheit { celsius * 1.8 + 32.0 } else { celsius };
        (v + if v < 0.0 { -0.5 } else { 0.5 }) as i32
    }

    fn clock(&self, local: u64) -> String {
        let (h, m) = (local / HOUR % 24, local / 60 % 60);
        if self.kept.twelve { format!("{}:{m:02}", (h + 11) % 12 + 1) } else { format!("{h:02}:{m:02}") }
    }

    /// The clock on the wall.
    fn wall(&self) -> (String, &'static str) {
        if self.desk.now == 0 {
            return ("--:--".to_string(), "");
        }
        let local = here(self.desk.now, self.desk.zone);
        (self.clock(local), if !self.kept.twelve { "" } else if local / HOUR % 24 < 12 { "AM" } else { "PM" })
    }

    fn date(&self) -> String {
        if self.desk.now == 0 {
            return "The time isn't known yet".to_string();
        }
        let local = here(self.desk.now, self.desk.zone);
        let (_, month, day) = luneo_beam_home::day(local);
        format!("{} {day} {}", weekday(local), MONTHS[(month as usize - 1) % 12])
    }

    /// How old it is, or why there is none. Something to worry about?
    pub(super) fn news(&mut self) -> (String, bool) {
        if !self.searching && let Some(get) = self.caller.at(0) {
            return match get.state {
                State::Asks => ("Waiting for your answer".to_string(), true),
                _ => ("Asking for the weather".to_string(), false),
            };
        }
        let trouble = (!self.desk.trouble.is_empty()).then(|| self.desk.trouble.clone());
        let Some(forecast) = &self.forecast else { return (trouble.unwrap_or_default(), true) };
        let at = self.clock(here(forecast.now.time, if self.desk.now > 0 { self.desk.zone } else { forecast.zone }));
        let old = self.now().saturating_sub(self.kept.asked.max(forecast.now.time));
        match trouble {
            Some(why) => (format!("From {at}: {why}"), true),
            None if old > DAY => (format!("{} days old", old / DAY), true),
            None => (format!("From {at}"), false),
        }
    }

    pub(super) fn paint(&mut self, p: &mut Paint) -> Drops {
        let (forecast, time) = (self.forecast.clone(), self.now());
        let now = forecast.as_ref().and_then(|f| f.at(time));
        let (top, bottom) = colours(now.as_ref());
        p.sky(top, bottom);
        match self.desk.screen {
            Screen::Search => self.search(p),
            Screen::Results => self.results(p),
            Screen::Settings => self.settings(p),
            Screen::Main => {
                let drops = match self.kept.view {
                    0 => self.today(p, forecast.as_deref(), now, time),
                    1 => self.days(p, forecast.as_deref(), time),
                    _ => self.only_clock(p, now),
                };
                if self.kept.view < 2 {
                    let (news, bad) = self.news();
                    p.text(LEFT, 263, SMALL, GREY, THANKS[bad as usize]);
                    p.right(RIGHT, 263, SMALL, if bad { AMBER } else { GREY }, &cut(&news, if bad { 24 } else { 16 }));
                }
                return drops;
            }
        }
        Drops::default()
    }

    fn today(&mut self, p: &mut Paint, forecast: Option<&Forecast>, now: Option<Now>, time: u64) -> Drops {
        let (clock, half) = self.wall();
        let end = p.digits(LEFT, 22, 50, WHITE, &clock);
        p.text(end, 22, TALL, WHITE, half);
        p.text(LEFT, 84, TALL, WHITE, &self.date());
        let place = self.kept.place.as_ref().map_or("", |p| &p.name);
        p.short(LEFT, 106, TALL, AMBER, place, 19);
        let mut drops = Drops::default();
        let (Some(forecast), Some(now)) = (forecast, now) else {
            let (news, _) = self.news();
            for (i, line) in (0..).zip(wrap(&news, 26)) {
                p.text(LEFT, 160 + i * 20, LARGE, WHITE, &line);
            }
            return drops;
        };
        let (kind, words) = sky(now.code);
        drops = self.now_symbol(p, 446.0 / WIDE, 48.0, 27.0, kind, now.day);
        let heat = format!("{}°", self.heat(now.heat));
        let wide = Paint::digits_width(38, &heat);
        p.digits(RIGHT - wide, 27, 38, WHITE, &heat);
        p.right(RIGHT, 84, TALL, WHITE, words);
        if now.humidity > 0 {
            let (wind, unit) = if self.kept.fahrenheit { (now.wind * 0.621_371, "mph") } else { (now.wind, "km/h") };
            p.right(RIGHT, 106, SMALL, WHITE, &format!("feels like {}°", self.heat(now.feels)));
            p.right(RIGHT, 117, SMALL, WHITE, &format!("wind {} {unit} {}", (wind + 0.5) as u32, compass(now.from)));
            p.right(RIGHT, 128, SMALL, WHITE, &format!("humidity {}%", now.humidity));
        }
        if let Some(day) = forecast.days.iter().rfind(|d| d.time <= time).filter(|d| d.sunrise > 0 && d.sunset > 0) {
            let at = |t| self.clock(here(t, forecast.zone));
            p.text(LEFT, 128, SMALL, WHITE, &format!("sun {} - {}", at(day.sunrise), at(day.sunset)));
        }
        const STEP: i32 = (RIGHT - LEFT) / 8;
        p.glass(LEFT - 12, 146, RIGHT - LEFT + 24, 110, DARK, 130);
        let next = forecast.hours.iter().filter(|h| h.time + HOUR > time).step_by(2).take(8);
        for (i, hour) in (0..).zip(next) {
            let x = LEFT + STEP * i + STEP / 2;
            let local = here(hour.time, forecast.zone) / HOUR % 24;
            let name = if self.kept.twelve { format!("{}{}", (local + 11) % 12 + 1, if local < 12 { "am" } else { "pm" }) } else { format!("{local:02}") };
            p.centre(x, 151, TALL, GREY, &name);
            symbol(p, x as f32 / WIDE, 187.0, 15.0, sky(hour.code).0, hour.day);
            p.centre(x + 4, 209, TALL, WHITE, &format!("{}°", self.heat(hour.heat)));
            if let Some(rain) = hour.rain {
                p.centre(x, 230, SMALL, if rain >= 20 { BLUE } else { GREY }, &format!("{rain}%"));
                p.bar(x - 25, 242, 50, 6, 0x28_3448);
                p.bar(x - 25, 242, rain as i32 / 2, 6, BLUE);
            }
        }
        drops
    }

    /// The large one, whose rain falls.
    fn now_symbol(&self, p: &mut Paint, x: f32, y: f32, size: f32, kind: Sky, day: bool) -> Drops {
        let count = match kind {
            Sky::Drizzle => 5,
            Sky::Rain => 11,
            Sky::Snow => 9,
            _ => {
                symbol(p, x, y, size, kind, day);
                return Drops::default();
            }
        };
        let (top, bottom) = if kind == Sky::Rain { (0x98_A0B4, 0x58_6074) } else { (0xD0_D8E4, 0x88_94A8) };
        p.cloud(x, y - 0.25 * size, size, top, bottom);
        Drops { place: (((x - 0.6 * size) * WIDE) as i32, (y + 0.28 * size) as i32, (1.4 * size * WIDE) as i32, (0.85 * size) as i32), count, snow: kind == Sky::Snow }
    }

    fn days(&self, p: &mut Paint, forecast: Option<&Forecast>, time: u64) -> Drops {
        p.short(LEFT, 24, LARGE, AMBER, self.kept.place.as_ref().map_or("", |p| &p.name), 19);
        p.right(RIGHT, 24, LARGE, WHITE, &self.wall().0);
        let Some(forecast) = forecast else { return Drops::default() };
        let days: Vec<_> = forecast.days.iter().filter(|d| d.time + DAY > time).take(7).collect();
        let least = days.iter().map(|d| d.least).fold(100.0, f32::min);
        let most = days.iter().map(|d| d.most).fold(-100.0, f32::max);
        // From the coldest to the warmest of all days.
        const BAR: (i32, i32) = (342, 178);
        let at = |heat: f32| BAR.0 + ((heat - least) / (most - least).max(1.0) * BAR.1 as f32) as i32;
        for (i, day) in (0..).zip(days) {
            let y = 50 + i * 30;
            p.glass(LEFT - 12, y, RIGHT - LEFT + 24, 28, DARK, 130);
            let local = here(day.time, forecast.zone);
            let name = if day.time <= time { "Today" } else { weekday(local) };
            p.text(LEFT, y + 6, TALL, WHITE, name);
            symbol(p, 226.0 / WIDE, y as f32 + 14.0, 12.0, sky(day.code).0, true);
            p.right(330, y + 6, TALL, GREY, &format!("{}°", self.heat(day.least)));
            p.bar(BAR.0, y + 11, BAR.1, 6, 0x28_3448);
            let (from, to) = (at(day.least), at(day.most));
            for x in from..to.max(from + 6) {
                let warm = (((day.least + (day.most - day.least) * (x - from) as f32 / (to - from).max(1) as f32) + 5.0) / 33.0).clamp(0.0, 1.0);
                let colour = if warm < 0.5 { mix(0x40_90FF, 0x60_D890, (warm * 512.0) as u32) } else { mix(0x60_D890, 0xFF_8030, (warm * 512.0) as u32 - 256) };
                p.bar(x, y + 10, 1, 8, colour);
            }
            p.text(530, y + 6, TALL, WHITE, &format!("{}°", self.heat(day.most)));
            if let Some(rain) = day.rain {
                p.right(RIGHT, y + 6, TALL, if rain >= 20 { BLUE } else { GREY }, &format!("{rain}%"));
            }
        }
        Drops::default()
    }

    fn only_clock(&mut self, p: &mut Paint, now: Option<Now>) -> Drops {
        let (clock, half) = self.wall();
        // It never stays at one place for long: a tube remembers.
        let minute = self.desk.now / 60;
        let (dx, dy) = ((minute % 9) as i32 * 4 - 16, (minute / 9 % 7) as i32 * 2 - 6);
        let middle = WIDTH as i32 / 2 + dx;
        p.digits(middle - Paint::digits_width(98, &clock) / 2, 42 + dy, 98, WHITE, &clock);
        let date = self.date();
        p.centre(middle, 160 + dy, LARGE, WHITE, &if half.is_empty() { date } else { format!("{half} {date}") });
        let Some(now) = now else { return Drops::default() };
        let (kind, words) = sky(now.code);
        let text = format!("{}° {words}", self.heat(now.heat));
        let wide = LARGE.width(text.chars().count());
        let left = middle - (wide + 90) / 2;
        let drops = self.now_symbol(p, (left + 35) as f32 / WIDE, 216.0 + dy as f32, 19.0, kind, now.day);
        p.text(left + 90, 209 + dy, LARGE, AMBER, &text);
        drops
    }

    fn settings(&self, p: &mut Paint) {
        p.text(LEFT, 26, HUGE, AMBER, "Weather");
        let place = self.kept.place.as_ref().map_or("not set".to_string(), |p| p.name.clone());
        let rows = [("Place", &place[..]), ("Degrees", if self.kept.fahrenheit { "Fahrenheit" } else { "Celsius" }), ("Clock", if self.kept.twelve { "12 hours" } else { "24 hours" }), ("Back to the weather", "")];
        for (i, (name, value)) in (0..).zip(rows) {
            let y = 66 + i * 30;
            let on = self.desk.row as i32 == i;
            p.glass(LEFT - 12, y, RIGHT - LEFT + 24, 26, if on { AMBER } else { DARK }, if on { 256 } else { 130 });
            p.text(LEFT, y + 5, LARGE, if on { DARK } else { WHITE }, name);
            p.right(RIGHT, y + 5, LARGE, if on { DARK } else { AMBER }, &cut(value, 17));
        }
        for (i, line) in (0..).zip(["Left and right: today, days, clock.", "Weather data by Open-Meteo.com (CC BY 4.0),", "which gets the place and your address."]) {
            p.text(LEFT, 200 + i * 15, SMALL, GREY, line);
        }
    }

    fn search(&mut self, p: &mut Paint) {
        self.desk.entry.paint(p, 20, "The weather of which place?");
        let state = self.caller.at(0).filter(|_| self.searching).map(|g| &g.state);
        let (text, colour) = match state {
            Some(State::Asks) => ("Waiting for your answer", AMBER),
            Some(_) => ("Looking for it", WHITE),
            None if !self.desk.trouble.is_empty() => (&self.desk.trouble[..], AMBER),
            // Before anything goes there.
            None => ("Open-Meteo.com gets the place and your address", GREY),
        };
        // 39 letters are a line; on two there is room for all of it.
        for (i, line) in (0..).zip(wrap(text, 39)).take(2) {
            p.text(LEFT, 201 + i * 11, SMALL, colour, &line);
        }
    }

    fn results(&self, p: &mut Paint) {
        p.text(LEFT, 24, LARGE, AMBER, "Which one?");
        for (i, place) in (0..).zip(&self.desk.found) {
            let y = 50 + i * 30;
            let on = self.desk.row as i32 == i;
            p.glass(LEFT - 12, y, RIGHT - LEFT + 24, 28, if on { AMBER } else { DARK }, if on { 256 } else { 130 });
            p.short(LEFT, y + 2, TALL, if on { DARK } else { WHITE }, &place.name, 39);
            p.short(LEFT, y + 19, SMALL, if on { DARK } else { GREY }, &place.region, 39);
        }
    }
}
