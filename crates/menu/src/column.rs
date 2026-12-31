//! The menu as a column at the left edge: the menus as little pictures at its side, what is in one of them beside that, and the picture goes on to
//! the right of it. All pages look like that, too. The shell knows what is in the menus (`Bar`); here is only how they look, and all measures.

use crate::games::cut;
use crate::icons;
use crate::states::{Age, States};
use crate::view::*;
use alloc::{borrow::Cow, borrow::ToOwned, sync::Arc};
use luneo_beam_games::Name;
use luneo_beam_home::bar::{Bar, BarSpot, Entry, Kind};
use luneo_beam_home::{Section, Zone};
use luneo_beam_saves::{THUMB, Thumb};

/// As many rows as fit on every screen; a longer list moves.
pub(crate) const ROWS: usize = 10;
/// Of a page, at least.
const WIDTH: i32 = 186;
/// From the side of a page to its texts, to those behind a little picture, and from its other side to the values.
const TEXT: i32 = 14;
const BEHIND: i32 = 30;
const RIGHT: i32 = 10;
/// Letters in a line of what is to the right.
pub(crate) const ASIDE: usize = 12;

/// Where everything is on a screen of this size.
#[derive(Clone, Copy)]
pub(crate) struct Form {
    /// Left side and width of the page.
    pub x: i32,
    pub width: i32,
    /// Width of the edge with the menus, 0: there is no room for it.
    rail: i32,
    /// From one of them to the next.
    step: i32,
    title: i32,
    below: i32,
    /// The first row, how high each is, and the line that tells the buttons.
    pub rows: i32,
    pub row: i32,
    pub hint: i32,
    /// There is room for more to the right: where it begins.
    pub aside: Option<i32>,
}

/// In which menu a page is, and what there is of the menus.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rail {
    pub section: Section,
    /// A program is in front, with a menu of its own.
    pub program: bool,
    /// The arrows are here.
    pub has_keys: bool,
    /// They can be clicked.
    pub is_live: bool,
}

impl Form {
    /// For a page as wide as this at least; `None`: as wide as there is room, where nothing is to the right.
    pub fn new(v: &View, width: Option<i32>) -> Self {
        let (w, h) = v.size();
        let rail = match w {
            ..300 => 36,
            300..340 => 42,
            _ => 46,
        };
        let has_aside = v.is_fine();
        let width = width.unwrap_or(if has_aside { WIDTH } else { w - rail - w / 20 }).max(WIDTH);
        let rail = if rail + width > w { 0 } else { rail };
        let width = width.min(w);
        let end = rail + width;
        let aside = (has_aside && w - end >= THUMB.0 as i32 + 24).then_some(end + 8);
        let high = h >= 280;
        let (title, step) = if high { (24, 37) } else { (h / 15, 32) };
        let below = title + if high { 19 } else { 17 };
        let rows = below + if high { 18 } else { 16 };
        let row = if high { 18 } else { 15 };
        Self { x: rail, width, rail, step, title, below, rows, row, hint: rows + ROWS as i32 * row + if high { 13 } else { 7 }, aside }
    }

    /// Right side of the values.
    pub fn right(&self) -> i32 {
        self.x + self.width - RIGHT
    }

    pub fn text(&self) -> i32 {
        self.x + TEXT
    }

    /// Letters that fit into a row.
    pub fn letters(&self) -> usize {
        ((self.right() - self.text()) / LETTER) as usize
    }

    /// The grounds, the menus and the title. `right`: what is beside the page.
    pub fn draw(&self, v: &mut View, rail: Rail, title: &str, right: u32) {
        let (w, h) = v.size();
        let end = self.x + self.width;
        v.fill(0, 0, self.rail, h + 1, NIGHT);
        v.fill(self.x, 0, self.width, h + 1, PANEL);
        v.fill(end, 0, 2, h + 1, EDGE);
        v.fill(end + 2, 0, w - end - 1, h + 1, right);
        if self.rail > 0 {
            let all = Section::ALL.iter().map(|s| s.0).chain(rail.program.then_some(Section::Program));
            for (i, section) in all.enumerate() {
                let (x, y) = (self.rail - 24, self.title + 10 + i as i32 * self.step);
                let is_hot = rail.is_live && v.spot(0, y - 8, self.rail, self.step, Spot::Bar(BarSpot::Title(i)));
                let is_here = section == rail.section;
                if is_here {
                    v.fill(x - 8, y - 8, 32, 32, if rail.has_keys { ACCENT } else { PANEL });
                    v.fill(x - 8, y - 8, 3, 32, ACCENT);
                }
                let colour = match () {
                    _ if is_here && rail.has_keys => INK,
                    _ if is_here => ACCENT,
                    _ if is_hot => WHITE,
                    _ => DIM,
                };
                v.icon(x, y, colour, icons::of_section(section));
            }
        }
        // All titles are as high, and long ones narrower.
        let room = self.right() - self.text();
        let across = if title.len() as i32 * 2 * LETTER <= room { 2 } else { 1 };
        let (title, dots) = cut(title, (room / LETTER / across) as usize);
        v.letters((self.text() - across, self.title), (across, 2), ACCENT, format_args!("{title}{dots}"));
        v.fill(self.text(), self.rows - 7, room, 2, LINE);
    }

    /// Below the title.
    pub fn below(&self, v: &mut View, left: &str, right: core::fmt::Arguments) {
        v.text(self.text(), self.below, DIM, format_args!("{left}"));
        v.text_right(self.right(), self.below, DIM, right);
    }

    /// The ground of a row and its sign at the left.
    pub fn mark(&self, v: &mut View, (x, y, width): (i32, i32, i32), high: i32, is_marked: bool, is_hot: bool) {
        if is_marked || is_hot {
            v.fill(x, y, width, high, if is_marked { MARKED } else { HOVER });
        }
        if is_marked {
            v.fill(x, y, 3, high, ACCENT);
        }
    }

    /// Where a row is: its left side, and its width.
    pub fn across(&self) -> (i32, i32) {
        (self.x + 4, self.width - 8)
    }

    /// Which part of `len` is in sight, from `first` on, `seen` of them.
    pub fn track(&self, v: &mut View, first: usize, seen: usize, len: usize) {
        if len <= seen {
            return;
        }
        let (x, track) = (self.x + self.width - 5, ROWS as i32 * self.row);
        let height = (track as usize * seen / len).max(8) as i32;
        let at = ((track - height) as usize * first / (len - seen)) as i32;
        v.fill(x, self.rows, 3, track, LINE);
        v.fill(x, self.rows + at, 3, height, ACCENT);
    }
}

/// A small picture to the right, with a frame, and words below it. Returns where they end.
pub(crate) fn aside(v: &mut View, x: i32, picture: Option<&Arc<Thumb>>) -> i32 {
    let (w, h) = (THUMB.0 as i32, THUMB.1 as i32);
    let y = 62.min(v.size().1 / 5);
    v.fill(x, y, w + 4, h + 4, if picture.is_some() { ACCENT } else { LINE });
    v.fill(x + 2, y + 2, w, h, NIGHT | 0xFF00_0000);
    match picture {
        Some(picture) => v.picture = Some((x + 2, y + 2, picture.clone())),
        None => _ = v.text(x + 2 + (w - 80) / 2, y + h / 2 - 2, DIM, format_args!("no picture")),
    }
    y + h + 12
}

/// In letters that the font has.
pub(crate) fn plain(text: &str) -> Cow<'_, str> {
    if text.bytes().all(|b| (b' '..=b'~').contains(&b)) { Cow::Borrowed(text) } else { Cow::Owned(Name::new(text).as_str().to_owned()) }
}

/// What is known besides the menu itself.
pub(crate) struct Known<'a> {
    /// Of the program in front: its system, and its states with the time now.
    pub system: &'a str,
    pub states: Option<(&'a States, u64)>,
    pub zone: Zone,
}

/// A line between others is lower than they are.
fn height(e: &Entry, row: i32) -> i32 {
    if e.kind == Kind::Rule { row / 3 } else { row }
}

/// The menu that is open.
pub(crate) fn view(v: &mut View, bar: &Bar, known: &Known) {
    let Some(open) = &bar.open else { return };
    let f = Form::new(v, Some(0));
    let section = Section::ALL.get(open.title).map_or(Section::Program, |s| s.0);
    let title = bar.titles.get(open.title).map_or("", |t| t);
    f.draw(v, Rail { section, program: bar.program, has_keys: bar.on_edge, is_live: true }, &plain(title), SHADE);
    v.spot(f.x, 0, f.width, v.size().1 + 1, Spot::Bar(BarSpot::Ground));
    // The clock is there all the time, and what the program is.
    let system = if section == Section::Program { known.system } else { "" };
    match f.aside {
        Some(_) => {
            f.below(v, system, format_args!(""));
            if !bar.clock.is_empty() {
                let right = v.size().0 - 20;
                let width = bar.clock.len() as i32 * LETTER;
                v.fill(right - width - 6, f.title - 8, width + 12, 14, NIGHT);
                v.text(right - width, f.title - 4, LIGHT, format_args!("{}", plain(&bar.clock)));
            }
        }
        None => f.below(v, system, format_args!("{}", plain(&bar.clock))),
    }
    // So many from the first one on that the mark is in sight, and the one behind it.
    let room = ROWS as i32 * f.row + f.row / 3;
    let entries = &open.entries;
    let sum = |from: usize, to: usize| entries.get(from..to).map_or(0, |e| e.iter().map(|e| height(e, f.row)).sum::<i32>());
    let last = open.mark.map_or(0, |m| (m + 2).min(entries.len()));
    let first = (0..entries.len()).find(|first| sum(*first, last.max(*first)) <= room).unwrap_or(0);
    let (mut y, mut seen) = (f.rows, 0);
    let (left, width) = f.across();
    for (i, e) in entries.iter().enumerate().skip(first) {
        let high = height(e, f.row);
        if y + high > f.rows + room {
            break;
        }
        seen += 1;
        if e.kind == Kind::Rule {
            v.fill(f.text(), y + high / 2, f.right() - f.text(), 1, LINE);
            y += high;
            continue;
        }
        let can = e.kind == Kind::Choice;
        v.spot(left, y, width, high, Spot::Bar(BarSpot::Entry(i)));
        let is_marked = open.mark == Some(i) && !bar.on_edge;
        f.mark(v, (left, y, width), high, is_marked, false);
        let middle = y + (high - LETTER) / 2;
        match icons::of_sign(e.sign) {
            _ if e.is_on => v.fill(f.text() + 2, middle + 1, 6, 6, ACCENT),
            Some(icon) => v.icon(f.text() - 2, middle - 1, if is_marked { ACCENT } else { DIM }, icon),
            None => {}
        }
        let name = plain(&e.name);
        let name = name.trim_end_matches("...");
        let note = plain(&e.note);
        let letters = ((f.right() - f.x - BEHIND) / LETTER) as usize;
        let (name, dots) = cut(name, letters);
        let colour = if !can { DIM } else if is_marked { WHITE } else { LIGHT };
        v.text(f.x + BEHIND, middle, colour, format_args!("{name}{dots}"));
        // The keys of a keyboard only where there is room for them.
        if !note.is_empty() && name.len() + 1 + note.len() <= letters {
            v.text_right(f.right(), middle, DIM, format_args!("{note}"));
        }
        y += high;
    }
    f.track(v, first, seen, entries.len());
    let back = if bar.on_edge { "B close" } else if section == Section::Program { "B go on" } else { "B back" };
    let ok = if bar.on_edge { "A open" } else { "A choose" };
    let end = v.hints(f.text(), f.hint, ok);
    v.hints(end + LETTER, f.hint, back);
    if let (Section::Program, Some(x), Some((states, now))) = (section, f.aside, known.states)
        && let Some(newest) = states.iter().flatten().max_by_key(|s| s.number)
    {
        let y = aside(v, x, newest.picture.as_ref());
        // Over a bright picture nobody could read it otherwise.
        v.fill(x, y - 4, THUMB.0 as i32 + 4, 27, NIGHT);
        v.text(x + 3, y, WHITE, format_args!("Last state"));
        v.text(x + 3, y + 11, LIGHT, format_args!("{}", Age { now, then: newest.time, zone: known.zone }));
    }
}

/// What of the menu is there, in pixels of a screen of this size.
pub fn hit(size: (usize, usize), bar: &Bar, at: (i32, i32)) -> Option<BarSpot> {
    let mut v = View::new(size);
    v.point(at);
    view(&mut v, bar, &Known { system: "", states: None, zone: Zone::Utc });
    match v.under? {
        Spot::Bar(spot) => Some(spot),
        _ => None,
    }
}

/// How wide it is, in pixels: something else that has to be seen goes beside it.
pub fn place(size: (usize, usize)) -> (i32, i32, i32, i32) {
    let v = View::new(size);
    let f = Form::new(&v, Some(0));
    (0, 0, (f.x + f.width) * v.across(), size.1 as i32)
}
