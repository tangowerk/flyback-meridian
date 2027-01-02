//! The transcript in a terminal, and only the lines that changed. Any terminal gets letters in its own colours. One that has answered what it can do (`ask`)
//! is dressed: it has the colours of the device's screen, the menu bar, the status line, and pictures.

use crate::{ask::{Powers, QUESTIONS}, pictures::{self, Pictures}};
use alloc::{format, string::String, sync::Arc, vec, vec::Vec};
use core::fmt::Write;
use core::ops::Range;
use flyback_home::{Bar, Block, Cells, Ink, Letters, Line, Page, Part, Photo, Place, Status, Transcript, bar::Kind, grid_columns, item_width, shown_folder, typed_place, typed_rows};
use flyback_term::{GROUND, MENU, SONG_BAR, bar_row, colour, status_row};

/// Colours of its own: letter, ground; underlined, blinking.
type Own = (u32, u32, bool, bool);
/// Ink, and whether ground and letter are exchanged.
type Look = (Ink, bool, Option<Own>);
type Cell = (char, Look);
type Row = Vec<Cell>;

const PLAIN: Look = (Ink::Normal, false, None);
const DIM: Look = (Ink::Dim, false, None);
const BRIGHT: Look = (Ink::Bright, false, None);
/// Letters of a slider.
const BAR: usize = 20;
/// Rows of a screen of cells.
const MOST_CELLS: usize = 500;

const ENTER: &str = "\x1b[?1049h\x1b[?2004h\x1b[0m\x1b[2J";
/// Bytes for the terminal in one turn, and the rest of the row that reaches them: a screen full of colours is 60 KB, and takes several milliseconds to
/// be written.
const MOST_OUT: usize = 8 << 10;
/// A terminal with fewer letters in a line, or fewer lines, needs all of them for the text.
const FRAMED: (usize, usize) = (40, 12);
/// Gives the terminal back as it was.
const LEAVE: &str = "\x1b[0m\x1b[?2004l\x1b[?25h\x1b[?1049l";

/// What a file or a name has in it must not reach the terminal as an order, nor be wider than one letter.
fn clean(c: char) -> char {
    match c {
        ' '..='~' | '\u{A1}'..='\u{AC}' | '\u{AE}'..='\u{2FF}' | '\u{370}'..='\u{482}' | '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{205E}' | '\u{20A0}'..='\u{20BF}' | '\u{2100}'..='\u{22FF}' | '\u{2500}'..='\u{25FC}' => c,
        '\t' | '\u{A0}' => ' ',
        _ => '?',
    }
}

/// More of them in the screens of other computers: one wide in every terminal, too.
fn clean_cell(c: char) -> char {
    match c {
        '\u{2300}'..='\u{2319}' | '\u{2320}' | '\u{2321}' | '\u{2639}'..='\u{2647}' | '\u{2654}'..='\u{266F}' | '\u{2713}' | '\u{2717}' | '\u{2800}'..='\u{28FF}' => c,
        _ => clean(c),
    }
}

fn cells(text: &str, look: Look) -> impl Iterator<Item = Cell> + '_ {
    text.chars().map(move |c| (clean(c), look))
}

fn letters(line: &Line) -> Row {
    line.iter().flat_map(|s| cells(&s.text, (s.ink, false, None))).collect()
}

/// Into rows, at spaces if there are some.
fn wrap(row: Row, width: usize, out: &mut Vec<Row>) {
    let mut from = 0;
    while row.len() - from > width {
        let at = row[from + 1..=from + width].iter().rposition(|c| c.0 == ' ').map(|i| from + 1 + i);
        let end = at.unwrap_or(from + width);
        out.push(row[from..end].into());
        from = end + at.is_some() as usize;
    }
    out.push(row[from..].into());
}

/// Cut off or filled up.
fn fit(mut row: Row, width: usize) -> Row {
    if row.len() > width {
        row.truncate(width);
        if let Some(last) = row.last_mut() {
            last.0 = '…';
        }
    }
    row.resize(width, (' ', PLAIN));
    row
}

/// Letters in these colours.
fn painted(text: &str, ink: u32, paper: u32) -> Row {
    cells(text, (Ink::Normal, false, Some((ink, paper, false, false)))).collect()
}

/// What it is drawn for.
#[derive(Clone, Copy)]
struct Wear<'a> {
    columns: usize,
    height: usize,
    /// Columns of the shell, by which it goes up and down among things.
    grid: usize,
    /// `None`: a terminal of which nothing is known.
    powers: Option<Powers>,
    pictures: &'a Pictures,
    /// The whole path stands below.
    brief: bool,
}

impl Wear<'_> {
    /// Something to choose: on a ground of its own, or between brackets.
    fn button(&self, name: &str) -> Row {
        match self.powers {
            Some(_) => painted(&format!(" {name} "), colour(Ink::Bright), colour(Ink::Shade)),
            None => cells(&format!("[{name}]"), BRIGHT).collect(),
        }
    }
}

#[derive(Default)]
struct Laid {
    /// The pictures in it, and their rows.
    photos: Vec<(Arc<Photo>, usize)>,
    rows: Vec<Row>,
    /// Where the focus is.
    focus: Option<Range<usize>>,
    cursor: Option<(usize, usize)>,
}

impl Laid {
    /// One row of things to choose; `focus` is the one that has it.
    fn things(&mut self, things: impl Iterator<Item = Row>, focus: Option<usize>, gap: usize) {
        let mut row = Row::new();
        for (i, mut thing) in things.enumerate() {
            if i > 0 {
                row.extend(vec![(' ', PLAIN); gap]);
            }
            if focus == Some(i) {
                let end = thing.iter().rposition(|c| c.0 != ' ').map_or(thing.len(), |e| e + 1);
                thing[..end].iter_mut().for_each(|c| c.1.1 = true);
                self.focus = Some(self.rows.len()..self.rows.len() + 1);
            }
            row.extend(thing);
        }
        self.rows.push(row);
    }

    fn screen(&mut self, cells: &Cells, w: &Wear, chosen: bool) {
        let (columns, height) = (w.columns, w.height);
        let photo = cells.photo.as_ref().filter(|p| w.powers.is_some() && p.fits(cells.columns, cells.rows));
        let number = photo.and_then(|p| w.pictures.number(p));
        self.photos.extend(photo.filter(|_| w.powers.is_some_and(|p| p.pictures)).map(|p| (p.clone(), cells.rows)));
        let top = self.rows.len();
        // A screen with more lines than there are: those down to the cursor.
        let rows = cells.rows.min(MOST_CELLS).min(if cells.open { height.saturating_sub(cells.status.len()).max(1) } else { MOST_CELLS });
        let first = cells.cursor.map_or(0, |c| (c.0 + 1).min(cells.rows)).saturating_sub(rows);
        for row in first..first + rows {
            let letters = (0..cells.columns.min(columns)).map(|column| {
                // A picture's own dots, or two of its colours in each letter.
                if let Some(p) = photo {
                    return match (column.checked_sub(p.left).filter(|c| *c < p.columns), number) {
                        (None, _) => (' ', PLAIN),
                        (Some(_), Some(id)) => (pictures::PLACE, (Ink::Normal, false, Some((id, row as u32, false, false)))),
                        (Some(at), None) => {
                            let [upper, lower] = p.halves[row * p.columns + at];
                            ('▀', (Ink::Normal, false, Some((upper, lower, false, false))))
                        }
                    };
                }
                let cell = cells.cell(row, column);
                let (letter, reversed) = cells.letters.unicode(cell.letter);
                let (ink, paper) = (cells.colour(cell.ink), cells.colour(cell.paper));
                // The Amiga's letters above ASCII are Latin-1, and so is Unicode.
                let letter = if cells.letters == Letters::Petscii { letter } else { clean_cell(letter) };
                (letter, (Ink::Normal, reversed, Some((ink, paper, cell.underline, cell.blink))))
            });
            self.rows.push(letters.collect());
        }
        if cells.open {
            for line in &cells.status {
                let mut row = letters(line);
                row.truncate(columns);
                self.rows.push(row);
            }
        }
        if chosen {
            self.focus = Some(top..self.rows.len());
            self.cursor = cells.cursor.filter(|c| cells.open && c.0 < cells.rows).map(|(row, column)| (top + row - first, column.min(columns - 1)));
        }
    }

    fn page(&mut self, page: &Page, columns: usize) {
        let top = self.rows.len();
        for r in &page.rows {
            let mut row = Row::new();
            if page.numbers > 0 {
                let number = if r.number > 0 { format!("{:>1$} ", r.number, page.numbers) } else { " ".repeat(page.numbers + 1) };
                row.extend(cells(&number, DIM));
            }
            let left = row.len();
            row.extend(letters(&r.line));
            let end = r.marked.end.min(columns.saturating_sub(left)) + left;
            if !r.marked.is_empty() && row.len() < end {
                row.resize(end, (' ', PLAIN));
            }
            for (_, look) in row.iter_mut().take(end).skip(left + r.marked.start) {
                look.1 = !r.marked.is_empty();
            }
            row.truncate(columns);
            self.rows.push(row);
        }
        for line in &page.status {
            let mut row = letters(line);
            row.truncate(columns);
            self.rows.push(row);
        }
        self.focus = Some(top..self.rows.len());
        self.cursor = page.cursor.map(|(row, column)| {
            let left = if row < page.rows.len() && page.numbers > 0 { page.numbers + 1 } else { 0 };
            (top + row, (left + column).min(columns - 1))
        });
    }
}

fn block(b: &Block, focus: Option<(usize, usize)>, w: &Wear) -> Laid {
    let (columns, grid) = (w.columns, w.grid);
    let mut l = Laid::default();
    if let Some(typed) = &b.typed {
        // Each line of what was pasted has its own.
        let mut before: Row = cells(shown_folder(&b.folder, w.brief), DIM).chain(cells(" ", DIM)).collect();
        for line in typed.split('\n') {
            wrap(before.drain(..).chain(cells(line, BRIGHT)).collect(), columns, &mut l.rows);
        }
    }
    for (i, part) in b.parts.iter().enumerate() {
        let chosen = focus.filter(|f| f.0 == i).map(|f| f.1);
        match part {
            Part::Text(lines) => lines.iter().for_each(|line| wrap(letters(line), columns, &mut l.rows)),
            Part::Items(items) => {
                let (across, width) = (grid_columns(items, grid), item_width(items, grid));
                for (n, some) in items.chunks(across).enumerate() {
                    let at = chosen.and_then(|c| c.checked_sub(n * across)).filter(|c| *c < some.len());
                    let name = |i: &flyback_home::Item| cells(&i.name, PLAIN).chain(cells(" ", DIM)).chain(cells(&i.note, DIM)).collect();
                    l.things(some.iter().map(|i| fit(name(i), width - 1)), at, 1);
                }
            }
            Part::Slider { name, value, min, max } => {
                let all = (*max as i64 - *min as i64).max(1);
                let full = ((*value as i64 - *min as i64) * BAR as i64 / all).clamp(0, BAR as i64) as usize;
                let row = match w.powers {
                    Some(_) => cells(&format!("{name} {}", "━".repeat(full)), PLAIN).chain(cells(&"─".repeat(BAR - full), DIM)).chain(cells(&format!(" {value}"), PLAIN)).collect(),
                    None => cells(&format!("{name} [{}{}] {value}", "#".repeat(full), "-".repeat(BAR - full)), PLAIN).collect(),
                };
                l.things([row].into_iter(), chosen, 0);
            }
            Part::Buttons(names) => l.things(names.iter().map(|n| w.button(n)), chosen, 1),
            Part::Guest { title, stands, lines } => {
                l.things([w.button(title).into_iter().chain(cells("  ", DIM)).chain(cells(stands.words(), DIM)).collect()].into_iter(), chosen, 0);
                lines.iter().for_each(|line| wrap(letters(line), columns, &mut l.rows));
            }
            Part::Page(page) => l.page(page, columns),
            Part::Cells(cells) => l.screen(cells, w, chosen.is_some()),
        }
    }
    if b.busy {
        l.rows.push(cells("...", DIM).collect());
    }
    l.rows.iter_mut().for_each(|r| r.truncate(columns));
    l
}

/// Row and column of the cursor follow the rows.
fn typing(t: &Transcript, w: &Wear) -> Laid {
    if t.starting {
        return Laid::default();
    }
    let (folder, columns) = (shown_folder(&t.folder, w.brief), w.columns);
    let mut row: Row = cells(folder, DIM).chain(cells(" ", DIM)).collect();
    let cursor = row.len() + t.cursor;
    row.extend(cells(&t.typing, BRIGHT).chain(cells(&t.hint, DIM)));
    let letters = folder.chars().chain([' ']).chain(t.typing.chars()).chain(t.hint.chars());
    let places = typed_rows(letters, columns, cursor);
    let rows = places.iter().map(|r| row[r.clone()].into()).collect();
    Laid { rows, cursor: Some(typed_place(&places, columns, cursor)), ..Laid::default() }
}

#[derive(Default)]
struct Sight {
    rows: Vec<Row>,
    cursor: Option<(usize, usize)>,
    /// Those in sight, and some close by.
    photos: Vec<(Arc<Photo>, usize)>,
}

/// The text that is in sight.
fn lay_out(t: &Transcript, w: &Wear) -> Sight {
    let (columns, height) = (w.columns, w.height);
    if let Some((_, page)) = t.whole_page() {
        let mut l = Laid::default();
        l.page(page, columns);
        // Made for another size until the shell has heard of this one: the part with the cursor.
        let first = l.cursor.map_or(0, |c| (c.0 + 1).saturating_sub(height));
        return Sight { rows: l.rows.into_iter().skip(first).take(height).collect(), cursor: l.cursor.map(|c| (c.0 - first, c.1)), photos: Vec::new() };
    }
    if let Some((_, cells)) = t.framed() {
        let mut l = Laid::default();
        l.screen(cells, w, true);
        return Sight { rows: l.rows, cursor: l.cursor, photos: l.photos };
    }
    let last = typing(t, w);
    // From the end: only what may be in sight.
    let mut laid = vec![last];
    let mut all = laid[0].rows.len();
    let mut focus: Option<Range<usize>> = None;
    let mut needed = t.back + 2 * height;
    for (n, b) in t.blocks.iter().enumerate().rev() {
        if all >= needed && (focus.is_some() || t.focus.is_none_or(|f| n < f.block)) {
            break;
        }
        let place = |f: Place| (f.part, f.choice);
        let here = t.focus.filter(|f| f.block == n);
        let l = block(b, here.map(place), w);
        all += l.rows.len();
        if let Some(f) = &l.focus {
            // Counted from the end.
            focus = Some(all - f.end..all - f.start);
            needed = needed.max(all + height);
        }
        laid.push(l);
    }
    let mut up = t.back;
    if let Some(f) = focus {
        let above = height.saturating_sub(f.len()).min(1);
        up = up.min(f.start).max((f.end + above).saturating_sub(height));
    }
    let up = up.min(all.saturating_sub(height));
    let (end, mut rows, mut cursor, mut writing) = (all - up, Vec::new(), None, None);
    let start = end.saturating_sub(height);
    let mut at = 0;
    let mut photos = Vec::new();
    for l in laid.into_iter().rev() {
        photos.extend(l.photos);
        let is_line = at + l.rows.len() == all && l.focus.is_none();
        if let Some((row, column)) = l.cursor {
            let place = (at + row >= start && at + row < end).then(|| (at + row - start, column));
            if is_line { cursor = place } else { writing = place }
        }
        for row in l.rows {
            if (start..end).contains(&at) {
                rows.push(row);
            }
            at += 1;
        }
    }
    Sight { rows, cursor: writing.or(cursor.filter(|_| t.focus.is_none())), photos }
}

/// The menu that is open, over the upper lines. A terminal has no bar as long as nobody asks for it.
fn hang(bar: &Bar, columns: usize, height: usize, rows: &mut Vec<Row>) {
    let Some(open) = &bar.open else { return };
    let mut titles = Row::new();
    let mut at = 0;
    for (i, title) in bar.titles.iter().enumerate() {
        if i == open.title {
            at = titles.len();
        }
        titles.push((' ', PLAIN));
        titles.extend(cells(title, BRIGHT).map(|(c, look)| (c, (look.0, i == open.title, None))));
        titles.push((' ', PLAIN));
    }
    let room = height.saturating_sub(1).min(open.entries.len());
    rows.resize(rows.len().max(room + 1).min(height), Row::new());
    if let Some(row) = rows.first_mut() {
        *row = fit(titles, columns);
    }
    let width = Bar::width(&open.entries);
    // Down to the one that is marked.
    let first = open.mark.map_or(0, |m| (m + 1).saturating_sub(room));
    let at = at.min(columns.saturating_sub(width + 4));
    for (n, (row, e)) in rows.iter_mut().skip(1).zip(open.entries.iter().skip(first)).enumerate() {
        let look = if e.kind == Kind::Dim { DIM } else { BRIGHT };
        let mut entry: Row = match e.kind {
            Kind::Rule => cells(&"-".repeat(width), DIM).collect(),
            _ => {
                let sign = if Bar::indent(&open.entries) == 0 { "" } else if e.is_on { "* " } else { "  " };
                let left = width.saturating_sub(sign.len() + e.note.chars().count());
                cells(sign, look).chain(fit(cells(&e.name, look).collect(), left)).chain(cells(&e.note, DIM)).collect()
            }
        };
        if open.mark == Some(first + n) {
            entry.iter_mut().for_each(|c| c.1.1 = true);
        }
        let frame = |row: Row| cells("| ", DIM).chain(row).chain(cells(" |", DIM)).collect::<Row>();
        row.resize(row.len().max(at + width + 4), (' ', PLAIN));
        row.splice(at..at + width + 4, frame(entry));
        row.truncate(columns);
    }
}

/// A line of the frame: its ground, and words at their places.
struct Edge(Row);

impl Edge {
    fn new(columns: usize) -> Self {
        Self(painted(&" ".repeat(columns), colour(Ink::Normal), colour(Ink::Shade)))
    }

    /// There is a letter free at either side.
    fn write(&mut self, at: usize, text: &str, ink: u32, paper: u32) {
        for (to, from) in self.0.iter_mut().skip(at + 1).zip(painted(text, ink, paper)) {
            *to = from;
        }
    }
}

fn first(text: &str, long: usize) -> String {
    if text.chars().count() <= long { text.into() } else { text.chars().take(long.saturating_sub(1)).chain((long > 0).then_some('…')).collect() }
}

/// The bar as the device's screen has it.
fn bar(b: &Bar, columns: usize) -> Row {
    let (mut edge, inside, shade) = (Edge::new(columns), columns.saturating_sub(2), colour(Ink::Shade));
    let row = bar_row(b, inside);
    for (i, (title, &(at, long))) in b.titles.iter().zip(&row.titles).enumerate().skip(row.skip) {
        let title = first(title, long);
        if b.open.as_ref().is_some_and(|o| o.title == i) {
            edge.0.iter_mut().skip(at).take(long + 2).for_each(|c| *c = (' ', (Ink::Normal, false, Some((GROUND, colour(Ink::Normal), false, false)))));
            edge.write(at, &title, GROUND, colour(Ink::Normal));
        } else {
            edge.write(at, &title, colour(Ink::Bright), shade);
        }
    }
    if row.clock {
        edge.write(inside.saturating_sub(b.clock.chars().count()), &b.clock, colour(Ink::Normal), shade);
    }
    edge.0
}

fn status(s: &Status, columns: usize) -> Row {
    let (mut edge, shade) = (Edge::new(columns), colour(Ink::Shade));
    let row = status_row(s, columns.saturating_sub(2));
    edge.write(0, &row.folder, colour(Ink::Bright), shade);
    if let (Some((at, title, has_bar)), Some(p)) = (&row.song, &s.playing) {
        edge.write(*at, if p.paused { "‖" } else { "▶" }, colour(Ink::Bright), shade);
        edge.write(at + 2, title, colour(if p.paused { Ink::Dim } else { Ink::Normal }), shade);
        if *has_bar {
            let along = (SONG_BAR as u64 * p.at.min(p.all) as u64 / p.all.max(1) as u64) as usize;
            let from = at + 3 + title.chars().count();
            edge.write(from, &"━".repeat(along), colour(Ink::Normal), shade);
            edge.write(from + along, &"━".repeat(SONG_BAR - along), GROUND, shade);
        }
    }
    row.notes.iter().for_each(|(at, note)| edge.write(*at, note, colour(Ink::Normal), shade));
    edge.write(row.clock, &s.clock, colour(Ink::Normal), shade);
    edge.0
}

/// The open menu below the bar, on a ground of its own.
fn hang_dressed(b: &Bar, columns: usize, height: usize, rows: &mut Vec<Row>) {
    let Some(open) = &b.open else { return };
    let room = height.saturating_sub(1).min(open.entries.len());
    rows.resize(rows.len().max(room + 1).min(height), Row::new());
    if let Some(row) = rows.first_mut() {
        *row = bar(b, columns);
    }
    let (indent, width) = (Bar::indent(&open.entries), Bar::width(&open.entries).clamp(1, columns.saturating_sub(2).max(1)));
    let from = open.mark.map_or(0, |m| (m + 1).saturating_sub(room));
    let at = bar_row(b, columns.saturating_sub(2)).titles.get(open.title).map_or(0, |t| t.0).min(columns.saturating_sub(width + 2));
    for (n, (row, e)) in rows.iter_mut().skip(1).zip(open.entries.iter().skip(from)).enumerate() {
        let is_marked = open.mark == Some(from + n);
        let paper = if is_marked { colour(Ink::Normal) } else { MENU };
        let ink = |ink| if is_marked { GROUND } else { colour(ink) };
        let entry = if e.kind == Kind::Rule {
            painted(&"─".repeat(width + 2), colour(Ink::Shade), MENU)
        } else {
            let note = first(&e.note, width / 2);
            let left = width.saturating_sub(indent + note.chars().count());
            let name = first(&e.name, left);
            let gap = left - name.chars().count();
            let mut entry = painted(" ", ink(Ink::Normal), paper);
            if indent > 0 {
                // Not among the letters that `clean` lets through.
                entry.extend([(if e.is_on { '✓' } else { ' ' }, entry[0].1), entry[0]]);
            }
            entry.extend(painted(&name, ink(if e.kind == Kind::Dim { Ink::Dim } else { Ink::Bright }), paper));
            entry.extend(painted(&format!("{}{note} ", " ".repeat(gap)), ink(Ink::Dim), paper));
            entry
        };
        row.resize(row.len().max(at + width + 2), (' ', PLAIN));
        row.splice(at..at + width + 2, entry);
        row.truncate(columns);
    }
}

/// Whether there is room for the bar and the status line.
pub fn has_room(size: (usize, usize)) -> bool {
    size.0 >= FRAMED.0 && size.1 >= FRAMED.1
}

/// All of it, and the cursor if the keys go there.
fn all(t: &Transcript, w: &Wear) -> Sight {
    let (columns, height) = (w.columns, w.height);
    let framed = w.powers.is_some() && has_room((columns, height)) && !t.is_whole();
    let (above, below) = (framed && !t.bar.titles.is_empty(), framed && !t.status.folder.is_empty());
    let mut all = lay_out(t, &Wear { height: height - above as usize - below as usize, brief: below, ..*w });
    if above {
        all.rows.insert(0, bar(&t.bar, columns));
        all.cursor = all.cursor.map(|c| (c.0 + 1, c.1));
    }
    if below {
        all.rows.resize(height - 1, Row::new());
        all.rows.push(status(&t.status, columns));
    }
    if w.powers.is_some() { hang_dressed(&t.bar, columns, height, &mut all.rows) } else { hang(&t.bar, columns, height, &mut all.rows) }
    all.cursor = all.cursor.filter(|_| t.bar.open.is_none());
    all
}

/// The closest of the 256 colours: a cube of 6 by 6 by 6, and 24 greys.
fn of_256(c: u32) -> u32 {
    let rgb = [16, 8, 0].map(|s| (c >> s & 0xFF) as i32);
    let far = |o: [i32; 3]| (0..3).map(|i| (o[i] - rgb[i]).pow(2)).sum::<i32>();
    let steps = rgb.map(|v| if v < 48 { 0 } else if v < 115 { 1 } else { (v - 35) / 40 });
    let grey = ((rgb.iter().sum::<i32>() / 3 - 3) / 10).clamp(0, 23);
    if far([8 + 10 * grey; 3]) < far(steps.map(|s| if s == 0 { 0 } else { 55 + 40 * s })) { 232 + grey as u32 } else { (16 + 36 * steps[0] + 6 * steps[1] + steps[2]) as u32 }
}

/// A number from 0 to 255: thousands of them are in a picture, and `write!` takes its time.
fn number(n: u32, out: &mut String) {
    let n = n as u8;
    for (least, by) in [(100, 100), (10, 10), (0, 1)] {
        if n >= least {
            out.push((b'0' + n / by % 10) as char);
        }
    }
}

fn mix(c: u32, out: &mut String) {
    number(c >> 16 & 0xFF, out);
    out.push(';');
    number(c >> 8 & 0xFF, out);
    out.push(';');
    number(c & 0xFF, out);
}

/// The order for letters of this look in the terminal's own colours.
fn order(look: Look, out: &mut String) {
    *out += match look.0 {
        Ink::Shade | Ink::Dim => "\x1b[0;2m",
        Ink::Normal => "\x1b[0m",
        Ink::Bright => "\x1b[0;1m",
    };
    if let Some((ink, paper, underline, blink)) = look.2 {
        *out += "\x1b[38;2;";
        mix(ink, out);
        *out += ";48;2;";
        mix(paper, out);
        *out += if underline { ";4" } else { "" };
        *out += if blink { ";5m" } else { "m" };
    }
    if look.1 {
        *out += "\x1b[7m";
    }
}

/// The same in those of the device's screen.
fn order_dressed(letter: char, look: Look, powers: Powers, out: &mut String) {
    let (mut ink, mut paper, underline, blink) = match look.2 {
        // The row of a picture stands where the ground would.
        Some(own) if letter == pictures::PLACE => (own.0, GROUND, false, false),
        Some(own) => own,
        None => (colour(look.0), if look.1 { colour(Ink::Shade) } else { GROUND }, false, false),
    };
    if look.1 && look.2.is_some() {
        (ink, paper) = (paper, ink);
    }
    *out += "\x1b[0";
    for (way, c) in [(";38;", ink), (";48;", paper)] {
        *out += way;
        *out += if powers.true_colours { "2;" } else { "5;" };
        if powers.true_colours { mix(c, out) } else { number(of_256(c), out) }
    }
    *out += if underline { ";4" } else { "" };
    *out += if blink { ";5m" } else { "m" };
}

/// One terminal.
#[derive(Default)]
pub struct View {
    size: (usize, usize),
    shown: Vec<Row>,
    begun: bool,
    powers: Option<Powers>,
    pictures: Pictures,
    /// As it was shown.
    status: Status,
    /// Something has changed that isn't in the transcript.
    stale: bool,
    /// Some rows of the last picture are still to be written.
    unfinished: bool,
}

impl View {
    /// Instead of the first picture: the screen for it, and what the terminal is asked.
    pub fn greet(&mut self) -> String {
        self.begun = true;
        format!("{ENTER}{QUESTIONS}")
    }

    /// It has answered.
    pub fn dress(&mut self, powers: Powers) {
        (self.powers, self.size, self.stale) = (Some(powers), (0, 0), true);
    }

    /// Whether a terminal of this size has all that the device's screen has.
    pub fn is_dressed(&self, size: (usize, usize)) -> bool {
        self.powers.is_some() && has_room(size)
    }

    /// Whether it is to be shown again, although the transcript is the same: its status line isn't counted there.
    pub fn is_stale(&self, t: &Transcript) -> bool {
        self.stale || self.unfinished || self.is_dressed(self.size) && self.status != t.status
    }

    /// The rest of a picture doesn't wait for the time of the next one.
    pub fn is_unfinished(&self) -> bool {
        self.unfinished
    }

    /// The next part of a picture, if the terminal lacks one.
    pub fn more(&mut self) -> Option<String> {
        let (out, is_whole) = self.pictures.more()?;
        self.stale |= is_whole;
        Some(out)
    }

    /// The terminal is as it was before.
    pub fn leave(&mut self) -> String {
        self.pictures.leave() + LEAVE
    }

    /// `grid`: columns of the shell.
    pub fn show(&mut self, t: &Transcript, size: (usize, usize), grid: usize) -> String {
        let (columns, height) = (size.0.max(1), size.1.max(1));
        let together = self.powers.is_some_and(|p| p.together);
        let Sight { mut rows, cursor, photos } = all(t, &Wear { columns, height, grid: grid.clamp(1, columns), powers: self.powers, pictures: &self.pictures, brief: false });
        let mut out = String::new();
        if together {
            out += "\x1b[?2026h";
        }
        if !self.begun || self.size != size {
            out += if self.begun { "\x1b[0m\x1b[2J" } else { ENTER };
            (self.begun, self.size) = (true, size);
            self.shown = vec![Row::new(); height];
        }
        if self.powers.is_some() {
            // The ground is ours everywhere.
            rows.resize(height, Row::new());
            rows.iter_mut().for_each(|r| r.resize(columns, (' ', PLAIN)));
            self.status.clone_from(&t.status);
        }
        (self.stale, self.unfinished) = (false, false);
        out += &self.pictures.want(&photos);
        out += "\x1b[?25l";
        for (y, shown) in self.shown.iter_mut().enumerate() {
            let row = rows.get_mut(y).map(core::mem::take).unwrap_or_default();
            if *shown == row {
                continue;
            }
            if out.len() >= MOST_OUT {
                self.unfinished = true;
                break;
            }
            let _ = write!(out, "\x1b[{};1H\x1b[0m", y + 1);
            let mut before: Option<Cell> = None;
            for &(c, look) in &row {
                let is_other = before.map_or(self.powers.is_some() || look != PLAIN, |b| b.1 != look);
                if is_other {
                    match self.powers {
                        Some(p) => order_dressed(c, look, p, &mut out),
                        None => order(look, &mut out),
                    }
                }
                out.push(c);
                // The first letter of a picture says its row and that it is column 0; those behind it count on.
                if c == pictures::PLACE && (is_other || before.is_none_or(|b| b.0 != c)) && let Some((_, row, ..)) = look.2 {
                    out.extend([pictures::mark(row), pictures::mark(0)]);
                }
                before = Some((c, look));
            }
            // In the last column there is nothing left to clear, and the cursor still stands on the last letter.
            out += if row.len() < columns { "\x1b[0m\x1b[K" } else { "\x1b[0m" };
            *shown = row;
        }
        if let Some((row, column)) = cursor.filter(|_| !self.unfinished) {
            let _ = write!(out, "\x1b[{};{}H\x1b[?25h", row + 1, column + 1);
        }
        if together {
            out += "\x1b[?2026l";
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flyback_home::{Item, Span};

    /// What a terminal shows of which nothing is known.
    fn of(t: &Transcript, columns: usize, height: usize) -> Sight {
        all(t, &Wear { columns, height, grid: columns, powers: None, pictures: &Pictures::default(), brief: false })
    }

    fn text(t: &Transcript, size: (usize, usize)) -> Vec<String> {
        let rows = of(t, size.0, size.1).rows;
        assert!(rows.len() <= size.1 && rows.iter().all(|r| r.len() <= size.0));
        rows.iter().map(|r| r.iter().map(|c| c.0).collect::<String>().trim_end().into()).collect()
    }

    fn line(text: &str) -> Line {
        vec![Span { ink: Ink::Normal, text: text.into() }]
    }

    fn sample() -> Transcript {
        let item = |n: &str| Item { name: n.into(), note: "2 KB".into(), is_folder: false };
        let blocks = vec![
            Block { folder: "/".into(), typed: Some("ls".into()), parts: vec![Part::Items(vec![item("a"), item("bb"), item("c")])], busy: false },
            Block { folder: "/".into(), typed: Some("volume".into()), parts: vec![Part::Slider { name: "volume".into(), value: 50, min: 0, max: 100 }], busy: false },
            Block { folder: "/".into(), typed: Some("cat a".into()), parts: vec![Part::Text((0..30).map(|i| line(&format!("line {i}"))).collect())], busy: true },
        ];
        Transcript { blocks, folder: "/".into(), typing: "echo".into(), cursor: 4, ..Transcript::default() }
    }

    #[test]
    fn several_lines_in_the_prompt() {
        let mut t = sample();
        (t.typing, t.cursor) = ("for i in 1 2\ndo\ndone".into(), 15);
        assert_eq!(text(&t, (10, 5)), ["...", "/ for i in", " 1 2", "do", "done"]);
        assert_eq!(of(&t, 10, 5).cursor, Some((3, 2)));
        t.blocks.push(Block { folder: "/".into(), typed: Some(t.typing.clone()), ..Block::default() });
        t.typing.clear();
        assert_eq!(text(&t, (20, 4)), ["/ for i in 1 2", "do", "done", "/"]);
    }

    #[test]
    fn the_end_is_in_sight() {
        let mut t = sample();
        assert_eq!(text(&t, (20, 4)), ["line 28", "line 29", "...", "/ echo"]);
        assert_eq!(of(&t, 20, 4).cursor, Some((3, 6)));
        t.back = 2;
        assert_eq!(text(&t, (20, 4)), ["line 26", "line 27", "line 28", "line 29"]);
        t.back = 1000;
        assert_eq!(text(&t, (20, 5)), ["/ ls", "a 2 KB   bb 2 KB", "c 2 KB", "/ volume", "volume [##########--"]);
        assert_eq!(text(&t, (60, 5))[3], "volume [##########----------] 50");
        // Whatever has the focus is in sight.
        (t.back, t.focus) = (0, Some(Place { block: 0, part: 0, choice: 2 }));
        let rows = of(&t, 20, 4).rows;
        assert!(rows.iter().any(|r| r.first().is_some_and(|c| *c == ('c', (Ink::Normal, true, None)))));
        for width in 1..90 {
            for height in 1..12 {
                text(&t, (width, height));
            }
        }
    }

    #[test]
    fn a_menu_is_over_the_first_lines() {
        use flyback_home::bar::{Entry, Hanging};
        let mut t = sample();
        t.bar.titles = ["Flyback", "File"].map(String::from).into();
        let before = text(&t, (40, 12));
        assert!(!before[0].contains("Flyback"));
        let entry = |name: &str, note: &str, kind| Entry { name: name.into(), note: note.into(), kind, is_on: false, ..Entry::default() };
        t.bar.open = Some(Hanging { title: 1, entries: vec![entry("Open", "Enter", Kind::Choice), entry("", "", Kind::Rule), entry("Delete", "", Kind::Choice)], mark: Some(2) });
        let Sight { rows, cursor, .. } = of(&t, 40, 12);
        assert!(cursor.is_none() && rows[3][11].1.1 && !rows[1][11].1.1 && rows[0][10].1.1 && !rows[0][1].1.1);
        let after = text(&t, (40, 12));
        assert_eq!(after[0], " Flyback  File");
        assert!(after[1][9..].starts_with("| Open  Enter |") && after[2][9..].starts_with("| ----------- |") && after[3][9..].starts_with("| Delete      |"), "{after:?}");
        assert_eq!(after[4..], before[4..]);
        // One marked further down, and hardly any room.
        assert!(text(&t, (12, 3))[2].contains("Delete"));
        text(&t, (1, 1));
        text(&t, (5, 2));
    }

    #[test]
    fn nothing_of_a_file_is_an_order() {
        let mut t = Transcript::default();
        t.blocks.push(Block { parts: vec![Part::Text(vec![line("a\u{1b}[2Jb\u{9b}c\u{202e}d漢\u{301}")])], ..Block::default() });
        assert_eq!(text(&t, (40, 9))[0], "a?[2Jb?c?d??");
    }

    #[test]
    fn only_what_changed() {
        let mut t = sample();
        let mut v = View::default();
        assert!(v.show(&t, (40, 10), 40).starts_with(ENTER));
        t.typing.push('x');
        t.cursor += 1;
        let out = v.show(&t, (40, 10), 40);
        assert!(out.contains("echox") && !out.contains("line") && out.len() < 100, "{out:?}");
        assert!(v.show(&t, (41, 10), 40).contains("line 29"));
    }

    const ALL: Powers = Powers { true_colours: true, pictures: true, together: true };

    fn dressed(powers: Powers) -> View {
        let mut v = View::default();
        v.greet();
        v.dress(powers);
        v
    }

    #[test]
    fn a_terminal_that_can_has_the_whole_screen() {
        use flyback_home::Playing;
        let mut t = sample();
        (t.folder, t.bar.titles) = ("/games/c64".into(), ["Flyback", "File", "Edit", "View", "Apps"].map(String::from).into());
        let playing = Playing { title: "Galway".into(), paused: false, at: 30, all: 60 };
        t.status = Status { folder: "/games/c64".into(), playing: Some(playing), notes: vec!["exit 1".into()], clock: "12:34".into() };
        let seen = |t: &Transcript, size: (usize, usize)| -> (Vec<String>, Option<(usize, usize)>) {
            let s = all(t, &Wear { columns: size.0, height: size.1, grid: size.0, powers: Some(ALL), pictures: &Pictures::default(), brief: false });
            assert!(s.rows.len() <= size.1 && s.rows.iter().all(|r| r.len() <= size.0));
            (s.rows.iter().map(|r| r.iter().map(|c| c.0).collect::<String>()).collect(), s.cursor)
        };
        let (rows, cursor) = seen(&t, (80, 24));
        assert!(rows[0].starts_with(" Flyback   File   Edit   View   Apps ") && rows[23].starts_with(" /games/c64  ") && rows[23].ends_with("   ▶ Galway ━━━━━━━━━━   exit 1   12:34 "), "{rows:?}");
        // The whole path stands below.
        assert!(rows[22] == "c64 echo" && cursor == Some((22, 8)) && rows.len() == 24, "{rows:?}");
        // Without room for them all lines are the text's.
        assert_eq!(seen(&t, (39, 24)).0.last().unwrap(), "/games/c64 echo");
        assert_eq!(seen(&t, (80, 11)).0.last().unwrap(), "/games/c64 echo");
        for width in 1..90 {
            for height in 1..16 {
                seen(&t, (width, height));
            }
        }
        // A terminal of which nothing is known has none of it.
        assert_eq!(text(&t, (80, 24)).last().unwrap(), "/games/c64 echo");
        let mut v = dressed(ALL);
        assert!(v.is_stale(&t));
        let out = v.show(&t, (80, 24), 80);
        assert!(out.starts_with("\x1b[?2026h\x1b[0m\x1b[2J") && out.ends_with("\x1b[23;9H\x1b[?25h\x1b[?2026l") && !out.contains("\x1b[K") && !v.is_stale(&t), "{out:?}");
        assert!(out.contains("\x1b[0;38;2;255;168;32;48;2;10;6;2mline 29"), "{out:?}");
        // The minute goes on: only that line, though the transcript is the same.
        t.status.clock = "12:35".into();
        assert!(v.is_stale(&t));
        let out = v.show(&t, (80, 24), 80);
        assert!(out.contains("12:35") && !out.contains("line") && !out.contains("File"), "{out:?}");
        // With 256 colours.
        let out = dressed(Powers { true_colours: false, pictures: false, together: false }).show(&t, (80, 24), 80);
        assert!(out.contains("\x1b[0;38;5;214;48;5;232mline 29") && !out.contains(";2;") && !out.contains("2026"), "{out:?}");
    }

    #[test]
    fn a_menu_hangs_from_the_bar() {
        use flyback_home::bar::{Entry, Hanging};
        let mut t = sample();
        t.bar.titles = ["Flyback", "File"].map(String::from).into();
        let entry = |name: &str, kind, is_on| Entry { name: name.into(), note: "F1".into(), kind, is_on, ..Entry::default() };
        t.bar.open = Some(Hanging { title: 1, entries: vec![entry("Open", Kind::Choice, false), entry("", Kind::Rule, false), entry("Status", Kind::Choice, true)], mark: Some(0) });
        for (columns, height) in (1..60).flat_map(|c| (1..20).map(move |h| (c, h))) {
            let s = all(&t, &Wear { columns, height, grid: columns, powers: Some(ALL), pictures: &Pictures::default(), brief: false });
            assert!(s.cursor.is_none() && s.rows.len() <= height && s.rows.iter().all(|r| r.len() <= columns), "{columns} {height}");
        }
        let s = all(&t, &Wear { columns: 50, height: 20, grid: 50, powers: Some(ALL), pictures: &Pictures::default(), brief: false });
        let rows: Vec<String> = s.rows.iter().map(|r| r.iter().map(|c| c.0).collect()).collect();
        assert_eq!(rows[1][10..].trim_end(), "   Open    F1", "{rows:?}");
        assert!(rows[2].ends_with("──────────────") && rows[3].contains(" ✓ Status  F1 "), "{rows:?}");
        assert_eq!(s.rows[1][10].1.2, Some((GROUND, colour(Ink::Normal), false, false)));
    }

    #[test]
    fn pictures_come_when_they_are_there() {
        let (columns, rows) = (4, 2);
        let photo = Photo { left: 1, columns: 2, width: 60, height: 60, dots: vec![9; 60 * 60 * 3], halves: vec![[0xFF0000, 0x00FF00]; 4] };
        let cell = flyback_home::Cell { letter: '#', ink: 0, paper: 0, underline: false, blink: false };
        let cells = Cells { columns, rows, cells: vec![cell; 8], colours: vec![0xFFFFFF], photo: Some(Arc::new(photo)), ..Cells::default() };
        let t = Transcript { blocks: vec![Block { parts: vec![Part::Cells(Arc::new(cells))], ..Block::default() }], ..Transcript::default() };
        // Any other terminal has the letters.
        assert_eq!(text(&t, (20, 5))[0], "####");
        let mut v = dressed(ALL);
        let out = v.show(&t, (50, 20), 50);
        assert!(out.contains(" \x1b[0;38;2;255;0;0;48;2;0;255;0m▀▀") && !out.contains(pictures::PLACE) && !out.contains('#'), "{out:?}");
        while v.more().is_some() {}
        assert!(v.is_stale(&t));
        let out = v.show(&t, (50, 20), 50);
        let place = |mark: char| format!("\x1b[0;38;2;70;77;1;48;2;10;6;2m{0}{mark}\u{305}{0}\x1b[0;", pictures::PLACE);
        assert!(out.contains(&place('\u{305}')) && out.contains(&place('\u{30D}')) && !out.contains('▀') && !v.is_stale(&t), "{out:?}");
        assert!(v.leave().contains("a=d,d=I,i=4607233") && v.leave() == LEAVE);
        // One that only has colours never gets the dots.
        let mut v = dressed(Powers { pictures: false, ..ALL });
        assert!(v.show(&t, (50, 20), 50).contains('▀') && v.more().is_none());
    }

    /// The whole picture in parts, and the same as in one.
    #[test]
    fn a_large_picture_comes_in_parts() {
        let cell = |i: usize| flyback_home::Cell { letter: '#', ink: (i % 250) as u8, paper: (i % 13) as u8, underline: false, blink: false };
        let cells = Cells { columns: 100, rows: 30, cells: (0..3000).map(cell).collect(), colours: (0..255).map(|i| i * 0x01_0305).collect(), ..Cells::default() };
        let t = Transcript { blocks: vec![Block { parts: vec![Part::Cells(Arc::new(cells))], ..Block::default() }], ..Transcript::default() };
        let (mut v, mut times, mut all) = (View::default(), 0, String::new());
        while times == 0 || v.is_unfinished() {
            let out = v.show(&t, (100, 40), 100);
            // One row more than there should be at the most.
            assert!(out.len() < MOST_OUT + 5000 && v.is_unfinished() != out.contains("\x1b[?25h"), "{}", out.len());
            (all, times) = (all + &out, times + 1);
        }
        assert!(times > 5 && !v.is_stale(&t) && all.matches('#').count() == 3000);
        assert!((1..=30).all(|row| all.matches(&format!("\x1b[{row};1H\x1b[0m\x1b[0m\x1b[38")).count() == 1));
    }

    #[test]
    fn numbers_are_written() {
        for n in 0..=255 {
            let mut out = String::new();
            number(n, &mut out);
            assert_eq!(out, format!("{n}"));
        }
    }

    #[test]
    fn colours_of_256() {
        assert_eq!([0, 0xFFFFFF, 0xFF0000, 0x808080, 0xFFA820].map(of_256), [16, 231, 196, 244, 214]);
    }

    #[test]
    fn a_program_between_the_bars() {
        use flyback_home::Cell;
        for (size, rows) in [((40, 12), 10), ((80, 25), 23), ((100, 36), 34)] {
            let (columns, all) = (size.0, size.0 * rows);
            let cell = |i: usize| Cell { letter: if i / columns == 0 { 'a' } else if i / columns == rows - 1 { 'z' } else { '.' }, ink: 1, paper: 0, underline: false, blink: false };
            let cells = Cells { columns, rows, cells: (0..all).map(cell).collect(), colours: vec![0, 0xFFFFFF], cursor: Some((0, 2)), open: true, framed: true, ..Cells::default() };
            let mut t = Transcript { blocks: vec![Block { typed: Some("part screen".into()), parts: vec![Part::Cells(cells.into())], ..Block::default() }], focus: Some(Place { block: 0, part: 0, choice: 0 }), ..Transcript::default() };
            t.bar.titles = vec!["Flyback".into(), "File".into()];
            (t.status.folder, t.status.clock) = ("/home".into(), "12:34".into());
            let mut view = View::default();
            view.powers = Some(Powers { true_colours: true, pictures: false, together: false });
            let out = view.show(&t, size, 20);
            let at = |words: &str| out.find(words).unwrap_or_else(|| panic!("no {words} in {out:?}"));
            assert!(at("Flyback") < at("aaaa") && at("aaaa") < at("zzzz") && at("zzzz") < at("12:34"), "{size:?}");
            assert!(!out.contains("part screen") && out.ends_with("\x1b[2;3H\x1b[?25h"), "{out:?}");
        }
    }

    #[test]
    fn screens_of_others_keep_their_colours() {
        use flyback_home::Cell;
        let cell = |letter| Cell { letter, ink: 1, paper: 0, underline: false, blink: false };
        let mut cells = Cells { columns: 4, rows: 2, cells: vec![cell('♥'), cell('\u{1b}'), cell('═'), cell('漢')], colours: vec![0x000080, 0xFFFF00], cursor: Some((1, 2)), status: vec![line("keys")], open: true, ..Cells::default() };
        let mut t = Transcript { blocks: vec![Block { parts: vec![Part::Cells(cells.clone().into())], ..Block::default() }], focus: Some(Place { block: 0, part: 0, choice: 0 }), ..Transcript::default() };
        let all = text(&t, (20, 6));
        assert_eq!(all[..3], ["♥?═?", "", "keys"]);
        let out = View::default().show(&t, (20, 6), 20);
        assert!(out.contains("\x1b[0m\x1b[38;2;255;255;0;48;2;0;0;128m♥?═?\x1b[0m") && out.ends_with("\x1b[2;3H\x1b[?25h"), "{out:?}");
        // In a terminal with too few lines the one with the cursor stays, and the keys.
        assert_eq!(text(&t, (20, 2)), ["", "keys"]);
        (cells.letters, cells.open) = (Letters::Petscii, false);
        cells.cells = vec![cell('\u{1}'), cell('\u{81}')];
        t.blocks[0].parts = vec![Part::Cells(cells.into())];
        assert_eq!(text(&t, (3, 6))[..2], ["AA", ""]);
    }
}
