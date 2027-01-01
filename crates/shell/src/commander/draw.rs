//! What the commander looks like: two blue panes with frames, or one where there is no room for two, and the keys below them. Where the mouse
//! hits something is known here, too.

use super::{
    Act, Commander,
    dialog::{Dialog, wrap},
    jobs::{Job, Sum, What},
    pane::{Look, Pane, Sort, UP, kind},
};
use crate::{fit::middle as cut, path, text};
use alloc::{collections::BTreeMap, format, string::String, vec, vec::Vec};
use flyback_home::{Cell, Cells, Entry, Kind, Zone};

/// From here on both panes are side by side.
const WIDE: usize = 70;

// Places in COLOURS.
const BLUE: u8 = 0;
const PALE: u8 = 1;
const DIM: u8 = 2;
const WHITE: u8 = 3;
const AMBER: u8 = 4;
const DARK: u8 = 5;
const GREEN: u8 = 6;
const ROSE: u8 = 7;
const ORANGE: u8 = 8;
const CYAN: u8 = 9;
const SHADE: u8 = 10;
const BOX: u8 = 11;
const RED: u8 = 12;

/// The blue that such programs always had, and Flyback's amber for whatever counts.
const COLOURS: [u32; 13] =
    [0x10_2070, 0xB0_C4F0, 0x68_80C8, 0xFF_FFFF, 0xFF_C040, 0x06_0A20, 0x70_F0A0, 0xF0_A0E8, 0xFF_9850, 0x60_E0F0, 0x20_3898, 0xC8_D0E0, 0xE0_4040];

const KEYS: [(&str, Act); 10] = [
    ("Help", Act::Help),
    ("Rename", Act::Rename),
    ("View", Act::View),
    ("Edit", Act::Edit),
    ("Copy", Act::Copy),
    ("Move", Act::Move),
    ("Folder", Act::Folder),
    ("Delete", Act::Delete),
    ("Menu", Act::Menu),
    ("End", Act::Leave),
];
/// Those that a narrow screen has room for, by their numbers.
const FEW: [(usize, &str); 6] = [(3, "View"), (5, "Copy"), (6, "Move"), (8, "Del"), (9, "Menu"), (10, "End")];

/// Where everything is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub columns: usize,
    pub rows: usize,
}

/// What the mouse is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// A row of a pane, counted from the first that is in sight.
    Row(usize, usize),
    /// Its title: the way to other places.
    Title(usize),
    Sort(usize, Sort),
    Key(Act),
    /// The line with what goes on.
    Below,
    Button(usize),
    Choice(usize),
    /// In the box, or beside it.
    Dialog(bool),
    Nothing,
}

impl Plan {
    pub fn is_wide(self) -> bool {
        self.columns >= WIDE
    }

    /// Rows of files: around them are the frame, the names of the columns, a line about them, what goes on, and the keys.
    pub fn files(self) -> usize {
        self.rows.saturating_sub(6)
    }

    /// The first column of a pane and how many it has.
    fn pane(self, side: usize) -> (usize, usize) {
        let half = self.columns / 2;
        match (self.is_wide(), side) {
            (false, _) => (0, self.columns),
            (true, 0) => (0, half),
            (true, _) => (half, self.columns - half),
        }
    }

    /// Columns for the name, and whether there is one for the date.
    fn name(self, width: usize) -> (usize, bool) {
        let inner = width - 2;
        let dated = inner >= if self.is_wide() { 36 } else { 40 };
        (inner - if dated { 16 } else { 8 }, dated)
    }

    fn key(self, column: usize) -> Option<Act> {
        if self.is_wide() {
            return KEYS.get(column / (self.columns / 10)).map(|k| k.1);
        }
        let mut at = 0;
        FEW.iter().find(|(n, name)| {
            at += if *n > 9 { 2 } else { 1 } + name.len() + 1;
            column < at
        })
        .map(|k| KEYS[k.0 - 1].1)
    }

    pub fn hit(self, row: usize, column: usize, active: usize, dialog: Option<&Dialog>) -> Hit {
        if let Some(d) = dialog {
            return Frame::of(d, self).hit(d, row, column);
        }
        if row + 1 >= self.rows {
            return self.key(column).map_or(Hit::Nothing, Hit::Key);
        }
        if row + 2 == self.rows {
            return Hit::Below;
        }
        let side = if self.is_wide() { (column >= self.columns / 2) as usize } else { active };
        let (x, width) = self.pane(side);
        match row {
            0 => Hit::Title(side),
            1 => {
                let (name, dated) = self.name(width);
                Hit::Sort(side, match column.saturating_sub(x + 2) {
                    c if c < name => Sort::Name,
                    c if !dated || c < name + 7 => Sort::Size,
                    _ => Sort::Date,
                })
            }
            _ if row < 2 + self.files() => Hit::Row(side, row - 2),
            _ => Hit::Nothing,
        }
    }
}

/// A box: where it is, and what is in which line.
struct Frame {
    row: usize,
    column: usize,
    width: usize,
    height: usize,
    words: Vec<String>,
    /// Lines of the list that are in sight.
    shown: usize,
    /// Of each button: its first column in the box and how many it has, and the line.
    buttons: Vec<(usize, usize, usize)>,
}

impl Frame {
    fn of(d: &Dialog, plan: Plan) -> Self {
        let most = plan.columns.saturating_sub(if plan.is_wide() { 16 } else { 2 }).min(64);
        let long = |s: &String| s.chars().count();
        let list = d.list.iter().map(|c| long(&c.name) + long(&c.note) + 2).max().unwrap_or(0);
        let buttons: usize = d.buttons.iter().map(|b| long(b) + 4).sum();
        let words = d.words.iter().map(long).max().unwrap_or(0);
        let wants = list.max(buttons).max(words).max(long(&d.title) + 4).max(if d.field.is_some() { most } else { 0 });
        let inner = wants.clamp(16, most - 4);
        let words: Vec<String> = d.words.iter().flat_map(|w| wrap(w, inner)).collect();
        let mut row = 0;
        let mut column = 0;
        let mut all = Vec::new();
        for b in &d.buttons {
            let width = long(b) + 2;
            if column > 0 && column + width > inner {
                (row, column) = (row + 1, 0);
            }
            all.push((column, width.min(inner), row));
            column += width + 1;
        }
        let around = 2 + d.field.is_some() as usize + if d.buttons.is_empty() { 0 } else { row + 1 + (!d.words.is_empty() || d.field.is_some()) as usize };
        let words = words.into_iter().take((plan.rows - 1).saturating_sub(around + d.list.len().min(3))).collect::<Vec<_>>();
        let shown = d.list.len().min((plan.rows - 1).saturating_sub(around + words.len()));
        let height = around + words.len() + shown;
        Self { row: (plan.rows - 1).saturating_sub(height) / 2, column: (plan.columns - inner - 4) / 2, width: inner + 4, height, words, shown, buttons: all }
    }

    /// The first line of the list, below the frame's own.
    fn list(&self, d: &Dialog) -> usize {
        1 + self.words.len() + d.field.is_some() as usize
    }

    /// Which entry is the first in sight.
    fn top(&self, d: &Dialog) -> usize {
        d.top.min(d.at).max((d.at + 1).saturating_sub(self.shown))
    }

    fn button(&self, i: usize) -> (usize, usize, usize) {
        let (column, width, line) = self.buttons[i];
        let lines = self.buttons.last().map_or(0, |b| b.2);
        (self.row + self.height - 2 - lines + line, self.column + 2 + column, width)
    }

    fn hit(&self, d: &Dialog, row: usize, column: usize) -> Hit {
        let is_in = (self.row..self.row + self.height).contains(&row) && (self.column..self.column + self.width).contains(&column);
        if let Some(i) = (0..self.buttons.len()).find(|i| {
            let (r, c, width) = self.button(*i);
            r == row && (c..c + width).contains(&column)
        }) {
            return Hit::Button(i);
        }
        let first = self.row + self.list(d);
        if is_in && (first..first + self.shown).contains(&row) { Hit::Choice(self.top(d) + row - first) } else { Hit::Dialog(is_in) }
    }
}

struct Canvas(Cells);

impl Canvas {
    fn new(plan: Plan) -> Self {
        let blank = Cell { letter: ' ', ink: PALE, paper: BLUE, underline: false, blink: false };
        Self(Cells { columns: plan.columns, rows: plan.rows, cells: vec![blank; plan.columns * plan.rows], colours: COLOURS.into(), border: COLOURS[BLUE as usize], open: true, ..Cells::default() })
    }

    /// Returns the column behind it.
    fn put(&mut self, row: usize, column: usize, words: &str, ink: u8, paper: u8) -> usize {
        let mut at = column;
        for c in words.chars().take(self.0.columns.saturating_sub(column)) {
            if let Some(cell) = self.0.cells.get_mut(row * self.0.columns + at) {
                // Names of a damaged disk may have anything in them.
                *cell = Cell { letter: if c.is_control() { '.' } else { c }, ink, paper, underline: false, blink: false };
            }
            at += 1;
        }
        at
    }

    fn fill(&mut self, row: usize, column: usize, width: usize, ink: u8, paper: u8) {
        for i in column..(column + width).min(self.0.columns) {
            if let Some(cell) = self.0.cells.get_mut(row * self.0.columns + i) {
                *cell = Cell { letter: ' ', ink, paper, underline: false, blink: false };
            }
        }
    }

    fn frame(&mut self, (row, column): (usize, usize), (width, height): (usize, usize), double: bool, ink: u8, paper: u8) {
        let [a, b, c, d, across, down] = if double { ['╔', '╗', '╚', '╝', '═', '║'] } else { ['┌', '┐', '└', '┘', '─', '│'] };
        let line = |a: char, b: char| [a].into_iter().chain((2..width).map(|_| across)).chain([b]).collect::<String>();
        self.put(row, column, &line(a, b), ink, paper);
        self.put(row + height - 1, column, &line(c, d), ink, paper);
        for row in row + 1..row + height - 1 {
            for column in [column, column + width - 1] {
                self.put(row, column, down.encode_utf8(&mut [0; 4]), ink, paper);
            }
        }
    }
}

fn ink_of(look: Look) -> u8 {
    match look {
        Look::Folder => WHITE,
        Look::Game => GREEN,
        Look::Media => ROSE,
        Look::Script => ORANGE,
        Look::Archive => CYAN,
        Look::Other => PALE,
    }
}

/// `28-12-26` would be read in three ways: the year first, as everywhere in the shell.
fn day(time: u64, zone: Zone) -> String {
    let time = zone.local(time);
    if time == 0 { String::new() } else { text::date(time)[2..].into() }
}

/// So many of the cells are full.
fn bar(done: u64, all: u64, width: usize) -> String {
    let full = done.saturating_mul(width as u64).checked_div(all).map_or(0, |n| (n as usize).min(width));
    (0..width).map(|i| if i < full { '█' } else { '░' }).collect()
}

pub fn seconds(n: u64) -> String {
    if n < 6000 { format!("{}:{:02}", n / 60, n % 60) } else { format!("{} hours", n / 3600) }
}

/// What a job is at, in one line.
fn about_job(job: &Job, more: usize, width: usize) -> String {
    let (p, sum) = (job.progress(), job.sum.get());
    let share = job.percent().map_or("...".into(), |n| format!("{n}%"));
    let files = if job.counted.get() { format!("{}/{}", p.files, sum.files) } else { format!("{}", p.files) };
    let mut end = format!(" {share} {files}");
    if job.paused {
        end = format!(" {share} stands still");
    } else if job.speed > 0 && !matches!(job.what, What::Delete) {
        end += &format!(" {}/s", text::size(job.speed));
        if let Some(left) = job.left() {
            end += &format!(" {}", seconds(left));
        }
    }
    if more > 0 {
        end += &format!(" +{more}");
    }
    let name = if p.name.is_empty() { &job.title } else { &p.name };
    let begin = format!("{} ", job.what.name());
    let room = width.saturating_sub(end.chars().count() + begin.len());
    format!("{begin}{}{end}", cut(name, room))
}

/// The same in the box about the jobs.
pub fn job_words(job: &Job, width: usize) -> Vec<String> {
    let (p, sum) = (job.progress(), job.sum.get());
    let mut all = vec![format!("{} {}", job.what.name(), cut(&job.title, width.saturating_sub(8)))];
    if !matches!(job.what, What::Delete) {
        all.push(format!("to {}", cut(&path::shown(&job.to), width.saturating_sub(4))));
    }
    all.push(String::new());
    if p.size > 0 {
        all.push(cut(&p.name, width));
        all.push(format!("{} {}%", bar(p.at, p.size, width.saturating_sub(6)), (p.at.saturating_mul(100) / p.size).min(100)));
    }
    if let Some(n) = job.percent() {
        all.push(format!("{} {n}%", bar(n, 100, width.saturating_sub(6))));
    }
    let of = if job.counted.get() { format!("{} of {}", p.files, text::count(sum.files, "file")) } else { format!("{}, counting", text::count(sum.files, "file")) };
    all.push(if matches!(job.what, What::Delete) { of } else { format!("{of}, {} of {}", text::size(p.bytes), text::size(sum.bytes)) });
    if job.speed > 0 && !job.paused {
        all.push(format!("{} a second{}", text::size(job.speed), job.left().map_or(String::new(), |s| format!(", {} left", seconds(s)))));
    }
    all
}

/// What is known of the folders' sizes.
pub struct Known<'a> {
    pub sums: &'a BTreeMap<String, Sum>,
    /// The one that is counted now, and how far that is.
    pub now: Option<(&'a str, Sum)>,
}

fn size_of(pane: &Pane, e: &Entry, known: &Known) -> (Option<u64>, String) {
    if e.kind != Kind::Folder {
        return (Some(e.size), text::size(e.size));
    }
    if pane.spot.inside.is_some() {
        return (None, "►".into());
    }
    let path = pane.path_of(e);
    match (known.sums.get(&path), known.now) {
        (Some(sum), _) => (Some(sum.bytes), text::size(sum.bytes)),
        (None, Some((now, sum))) if now == path => (Some(sum.bytes), format!("…{}", text::size(sum.bytes))),
        _ => (None, "►".into()),
    }
}

fn pane(canvas: &mut Canvas, plan: Plan, side: usize, p: &Pane, active: bool, known: &Known, zone: Zone) {
    let (x, width) = plan.pane(side);
    let (files, (name, dated)) = (plan.files(), plan.name(width));
    let frame = if active { AMBER } else { DIM };
    canvas.frame((0, x), (width, plan.rows - 2), active, frame, BLUE);
    let title = cut(&p.spot.shown(), width - 6);
    canvas.put(0, x + (width - title.chars().count() - 2) / 2, &format!(" {title} "), if active { DARK } else { PALE }, if active { AMBER } else { BLUE });
    let mut heads = vec![(x + 2, name, Sort::Name, "Name"), (x + 3 + name, 5, Sort::Size, "Size")];
    if dated {
        heads.push((x + 9 + name, 8, Sort::Date, if p.sort == Sort::Size { "Share" } else { "Date" }));
    }
    for (column, width, sort, words) in heads {
        let is_it = p.sort == sort || p.sort == Sort::Kind && sort == Sort::Name;
        let words = if p.sort == Sort::Kind && is_it { "Kind" } else { words };
        let sign = if !is_it { "" } else if p.reversed { "▲" } else { "▼" };
        let words = format!("{words}{sign}");
        canvas.put(1, column, &if sort == Sort::Name { words } else { format!("{words:>width$}") }, if is_it { AMBER } else { DIM }, BLUE);
    }
    let rows: Vec<(usize, Option<&Entry>)> = (p.top..p.view.len().min(p.top + files)).map(|i| (i, p.entry_at(i))).collect();
    let most = if p.sort == Sort::Size && dated { rows.iter().filter_map(|(_, e)| size_of(p, (*e)?, known).0).max().unwrap_or(0) } else { 0 };
    for (n, (i, e)) in rows.into_iter().enumerate() {
        let (row, here) = (2 + n, i == p.cursor);
        let marked = p.view.get(i).is_some_and(|v| *v != UP && p.marks.get(*v as usize) == Some(&true));
        let paper = match (here, active) {
            (true, true) => AMBER,
            (true, false) => SHADE,
            _ => BLUE,
        };
        let on = here && active;
        let look = e.map_or(Look::Folder, kind);
        let ink = if on { DARK } else if marked { AMBER } else { ink_of(look) };
        canvas.fill(row, x + 1, width - 2, ink, paper);
        if marked {
            canvas.put(row, x + 1, "√", if on { RED } else { AMBER }, paper);
        }
        let Some(e) = e else {
            canvas.put(row, x + 2, "..", ink, paper);
            canvas.put(row, x + 7 + name, "▲", if on { DARK } else { DIM }, paper);
            continue;
        };
        canvas.put(row, x + 2, &cut(&e.name, name), ink, paper);
        let (size, words) = size_of(p, e, known);
        let soft = if on { DARK } else if marked { AMBER } else { PALE };
        canvas.put(row, x + 3 + name, &format!("{words:>5}"), if size.is_some() || on { soft } else { DIM }, paper);
        if dated {
            let last = if p.sort == Sort::Size { size.map_or(String::new(), |s| bar(s, most, 8)) } else { format!("{:>8}", day(e.time, zone)) };
            canvas.put(row, x + 9 + name, &last, if on { DARK } else if p.sort == Sort::Size { CYAN } else { DIM }, paper);
        }
    }
    let (below, inner) = (2 + files, width - 4);
    if let Some(why) = &p.trouble {
        for (i, line) in wrap(why, inner).into_iter().take(4).enumerate() {
            canvas.fill(3 + i, x + 1, width - 2, WHITE, RED);
            canvas.put(3 + i, x + 2, &line, WHITE, RED);
        }
    } else if p.is_busy() && p.view.is_empty() {
        canvas.put(3, x + 2, "...", DIM, BLUE);
    } else if p.filter.is_empty() && p.all.is_empty() && !p.is_busy() {
        canvas.put(3, x + 2, "empty", DIM, BLUE);
    }
    let (words, ink) = if !p.filter.is_empty() {
        (format!("Find: {}_  {}", cut(&p.filter, inner / 2), p.view.iter().filter(|v| **v != UP).count()), AMBER)
    } else if p.marked.files > 0 {
        (format!("{} marked, {}", p.marked.files, text::size(p.marked.bytes)), AMBER)
    } else if let Some(e) = p.entry() {
        let time = zone.local(e.time);
        let time = if time == 0 || !active { String::new() } else { format!(" {} {}", text::date(time), text::clock(time)) };
        (format!("{}{time}", cut(&e.name, inner.saturating_sub(time.len()))), PALE)
    } else {
        (String::new(), PALE)
    };
    canvas.put(below, x + 2, &words, ink, BLUE);
    let room = p.room.map(|r| format!(" {}{} free of {} ", if r.about { "about " } else { "" }, text::size(r.free), text::size(r.all))).filter(|w| w.len() < inner);
    if let Some(words) = room {
        canvas.put(below + 1, x + width - 2 - words.len(), &words, if active { PALE } else { DIM }, BLUE);
    }
    if p.view.len() > files {
        // How far down it is.
        let at = 2 + (files - 1) * p.top / (p.view.len() - files);
        canvas.put(at, x + width - 1, "█", frame, BLUE);
    }
}

fn dialog(canvas: &mut Canvas, plan: Plan, d: &Dialog) {
    let f = Frame::of(d, plan);
    for row in 0..f.height {
        canvas.fill(f.row + row, f.column, f.width, DARK, BOX);
    }
    canvas.frame((f.row, f.column), (f.width, f.height), true, DARK, BOX);
    let title = format!(" {} ", cut(&d.title, f.width - 6));
    canvas.put(f.row, f.column + (f.width - title.chars().count()) / 2, &title, DARK, AMBER);
    let inner = f.width - 4;
    for (i, line) in f.words.iter().enumerate() {
        canvas.put(f.row + 1 + i, f.column + 2, line, DARK, BOX);
    }
    if let Some(field) = &d.field {
        let row = f.row + 1 + f.words.len();
        let from = (field.cursor + 1).saturating_sub(inner);
        let shown: String = field.text.iter().skip(from).take(inner).collect();
        canvas.fill(row, f.column + 2, inner, WHITE, BLUE);
        canvas.put(row, f.column + 2, &shown, if field.fresh { AMBER } else { WHITE }, BLUE);
        canvas.0.cursor = Some((row, f.column + 2 + field.cursor - from));
    }
    let top = f.top(d);
    for (i, c) in d.list.iter().enumerate().skip(top).take(f.shown) {
        let (row, on) = (f.row + f.list(d) + i - top, i == d.at);
        let paper = if on { AMBER } else { BOX };
        canvas.fill(row, f.column + 1, f.width - 2, DARK, paper);
        let note = c.note.chars().count();
        canvas.put(row, f.column + 2, &cut(&c.name, inner.saturating_sub(note + 1)), DARK, paper);
        canvas.put(row, f.column + 2 + inner.saturating_sub(note), &c.note, if on { DARK } else { BLUE }, paper);
    }
    if f.shown < d.list.len() {
        let at = (f.shown - 1) * top / (d.list.len() - f.shown);
        canvas.put(f.row + f.list(d) + at, f.column + f.width - 1, "█", DARK, BOX);
    }
    for (i, words) in d.buttons.iter().enumerate() {
        let (row, column, width) = f.button(i);
        let on = i == d.at;
        canvas.fill(row, column, width, DARK, if on { AMBER } else { PALE });
        canvas.put(row, column + 1, words, DARK, if on { AMBER } else { PALE });
    }
}

pub fn draw(c: &Commander, plan: Plan) -> Cells {
    let mut canvas = Canvas::new(plan);
    let known = Known { sums: &c.sums, now: c.counting() };
    if plan.is_wide() {
        (0..2).for_each(|side| pane(&mut canvas, plan, side, &c.panes[side], side == c.active, &known, c.zone));
    } else {
        pane(&mut canvas, plan, c.active, &c.panes[c.active], true, &known, c.zone);
    }
    let row = plan.rows - 2;
    let room = plan.columns - 2;
    let (words, ink) = if !c.note.is_empty() {
        (cut(&c.note, room), WHITE)
    } else if let Some(job) = c.jobs.all.front() {
        let n = job.percent().unwrap_or(0);
        // The whole line is the bar.
        canvas.fill(row, 0, (plan.columns as u64 * n / 100) as usize, WHITE, SHADE);
        (about_job(job, c.jobs.all.len() - 1, room), WHITE)
    } else if plan.is_wide() {
        ("Tab other side  Space marks  Letters find  / goes to a folder".into(), DIM)
    } else {
        let other = &c.panes[1 - c.active].spot;
        (format!("Tab: {}", cut(&other.shown(), room - 5)), DIM)
    };
    for (i, letter) in words.chars().enumerate() {
        if let Some(cell) = canvas.0.cells.get_mut(row * plan.columns + 1 + i) {
            (cell.letter, cell.ink) = (letter, ink);
        }
    }
    let row = plan.rows - 1;
    canvas.fill(row, 0, plan.columns, PALE, DARK);
    let mut key = |at: usize, n: usize, name: &str, width: usize| {
        let at = canvas.put(row, at, &format!("{n}"), WHITE, DARK);
        canvas.fill(row, at, width, DARK, PALE);
        canvas.put(row, at, name, DARK, PALE);
        at + width + 1
    };
    if plan.is_wide() {
        let each = plan.columns / 10;
        KEYS.iter().enumerate().for_each(|(i, (name, _))| _ = key(i * each, i + 1, name, each - 1 - (i == 9) as usize - (each > 8) as usize));
    } else {
        FEW.iter().fold(0, |at, (n, name)| key(at, *n, name, name.len()));
    }
    if let Some(d) = &c.dialog {
        dialog(&mut canvas, plan, d);
    }
    canvas.0
}
