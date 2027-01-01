//! The transcript in a terminal: letters only, in the terminal's own colours, and only the lines that changed.

use alloc::{format, string::String, vec, vec::Vec};
use core::fmt::Write;
use core::ops::Range;
use luneo_beam_home::{Bar, Block, Cells, Ink, Letters, Line, Page, Part, Place, Transcript, bar::Kind, grid_columns, item_width, typed_place, typed_rows};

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

/// Another screen, and the terminal is to say what is pasted.
const ENTER: &str = "\x1b[?1049h\x1b[?2004h\x1b[0m\x1b[2J";
/// Gives the terminal back as it was.
pub const LEAVE: &str = "\x1b[0m\x1b[?2004l\x1b[?25h\x1b[?1049l";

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

struct Laid {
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

    fn buttons(&mut self, names: &[String], chosen: Option<usize>) {
        self.things(names.iter().map(|n| cells(&format!("[{n}]"), BRIGHT).collect()), chosen, 1);
    }

    fn screen(&mut self, cells: &Cells, columns: usize, height: usize, chosen: bool) {
        let top = self.rows.len();
        // A screen with more lines than there are: those down to the cursor.
        let rows = cells.rows.min(MOST_CELLS).min(if cells.open { height.saturating_sub(cells.status.len()).max(1) } else { MOST_CELLS });
        let first = cells.cursor.map_or(0, |c| (c.0 + 1).min(cells.rows)).saturating_sub(rows);
        for row in first..first + rows {
            let letters = (0..cells.columns.min(columns)).map(|column| {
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

/// `grid`: columns of the shell, by which it goes up and down among things.
fn block(b: &Block, focus: Option<(usize, usize)>, columns: usize, height: usize, grid: usize) -> Laid {
    let mut l = Laid { rows: Vec::new(), focus: None, cursor: None };
    if let Some(typed) = &b.typed {
        // Each line of what was pasted has its own.
        let mut before: Row = cells(&b.folder, DIM).chain(cells(" ", DIM)).collect();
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
                    let name = |i: &luneo_beam_home::Item| cells(&i.name, PLAIN).chain(cells(" ", DIM)).chain(cells(&i.note, DIM)).collect();
                    l.things(some.iter().map(|i| fit(name(i), width - 1)), at, 1);
                }
            }
            Part::Slider { name, value, min, max } => {
                let all = (*max as i64 - *min as i64).max(1);
                let full = ((*value as i64 - *min as i64) * BAR as i64 / all).clamp(0, BAR as i64) as usize;
                let text = format!("{name} [{}{}] {value}", "#".repeat(full), "-".repeat(BAR - full));
                l.things([cells(&text, PLAIN).collect()].into_iter(), chosen, 0);
            }
            Part::Buttons(names) => l.buttons(names, chosen),
            Part::Guest { title, stands, lines } => {
                l.things([cells(&format!("[{title}]"), BRIGHT).chain(cells("  ", DIM)).chain(cells(stands.words(), DIM)).collect()].into_iter(), chosen, 0);
                lines.iter().for_each(|line| wrap(letters(line), columns, &mut l.rows));
            }
            Part::Page(page) => l.page(page, columns),
            Part::Cells(cells) => l.screen(cells, columns, height, chosen.is_some()),
        }
    }
    if b.busy {
        l.rows.push(cells("...", DIM).collect());
    }
    l.rows.iter_mut().for_each(|r| r.truncate(columns));
    l
}

/// Row and column of the cursor follow the rows.
fn typing(t: &Transcript, columns: usize) -> Laid {
    if t.starting {
        return Laid { rows: Vec::new(), focus: None, cursor: None };
    }
    let mut row: Row = cells(&t.folder, DIM).chain(cells(" ", DIM)).collect();
    let cursor = row.len() + t.cursor;
    row.extend(cells(&t.typing, BRIGHT).chain(cells(&t.hint, DIM)));
    let letters = t.folder.chars().chain([' ']).chain(t.typing.chars()).chain(t.hint.chars());
    let places = typed_rows(letters, columns, cursor);
    let rows = places.iter().map(|r| row[r.clone()].into()).collect();
    Laid { rows, focus: None, cursor: Some(typed_place(&places, columns, cursor)) }
}

/// What is in sight.
fn lay_out(t: &Transcript, columns: usize, height: usize, grid: usize) -> (Vec<Row>, Option<(usize, usize)>) {
    if let Some((_, page)) = t.whole_page() {
        let mut l = Laid { rows: Vec::new(), focus: None, cursor: None };
        l.page(page, columns);
        // Made for another size until the shell has heard of this one: the part with the cursor.
        let first = l.cursor.map_or(0, |c| (c.0 + 1).saturating_sub(height));
        return (l.rows.into_iter().skip(first).take(height).collect(), l.cursor.map(|c| (c.0 - first, c.1)));
    }
    let last = typing(t, columns);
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
        let l = block(b, here.map(place), columns, height, grid);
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
    for l in laid.into_iter().rev() {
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
    (rows, writing.or(cursor.filter(|_| t.focus.is_none())))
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

/// All of it, and the cursor if the keys go there.
fn all(t: &Transcript, columns: usize, height: usize, grid: usize) -> (Vec<Row>, Option<(usize, usize)>) {
    let (mut rows, cursor) = lay_out(t, columns, height, grid);
    hang(&t.bar, columns, height, &mut rows);
    (rows, cursor.filter(|_| t.bar.open.is_none()))
}

/// One terminal.
#[derive(Default)]
pub struct View {
    size: (usize, usize),
    shown: Vec<Row>,
    begun: bool,
}

impl View {
    /// `None`: nothing changed.
    pub fn show(&mut self, t: &Transcript, size: (usize, usize), grid: usize) -> Option<String> {
        let (columns, height) = (size.0.max(1), size.1.max(1));
        let (rows, cursor) = all(t, columns, height, grid.clamp(1, columns));
        let mut out = String::new();
        if !self.begun || self.size != size {
            out += if self.begun { "\x1b[0m\x1b[2J" } else { ENTER };
            (self.begun, self.size) = (true, size);
            self.shown = vec![Row::new(); height];
        }
        out += "\x1b[?25l";
        for (y, shown) in self.shown.iter_mut().enumerate() {
            let row = rows.get(y).cloned().unwrap_or_default();
            if *shown == row {
                continue;
            }
            let _ = write!(out, "\x1b[{};1H\x1b[0m", y + 1);
            let mut look = PLAIN;
            for (c, new) in &row {
                if *new != look {
                    look = *new;
                    out += match look.0 {
                        Ink::Shade | Ink::Dim => "\x1b[0;2m",
                        Ink::Normal => "\x1b[0m",
                        Ink::Bright => "\x1b[0;1m",
                    };
                    if let Some((ink, paper, underline, blink)) = look.2 {
                        let [r, g, b] = [16, 8, 0].map(|s| ink >> s & 0xFF);
                        let [pr, pg, pb] = [16, 8, 0].map(|s| paper >> s & 0xFF);
                        let _ = write!(out, "\x1b[38;2;{r};{g};{b};48;2;{pr};{pg};{pb}{}{}m", if underline { ";4" } else { "" }, if blink { ";5" } else { "" });
                    }
                    if look.1 {
                        out += "\x1b[7m";
                    }
                }
                out.push(*c);
            }
            // In the last column there is nothing left to clear, and the cursor still stands on the last letter.
            out += if row.len() < columns { "\x1b[0m\x1b[K" } else { "\x1b[0m" };
            *shown = row;
        }
        if let Some((row, column)) = cursor {
            let _ = write!(out, "\x1b[{};{}H\x1b[?25h", row + 1, column + 1);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luneo_beam_home::{Item, Span};

    fn text(t: &Transcript, size: (usize, usize)) -> Vec<String> {
        let (rows, _) = all(t, size.0, size.1, size.0);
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
        assert_eq!(lay_out(&t, 10, 5, 10).1, Some((3, 2)));
        t.blocks.push(Block { folder: "/".into(), typed: Some(t.typing.clone()), ..Block::default() });
        t.typing.clear();
        assert_eq!(text(&t, (20, 4)), ["/ for i in 1 2", "do", "done", "/"]);
    }

    #[test]
    fn the_end_is_in_sight() {
        let mut t = sample();
        assert_eq!(text(&t, (20, 4)), ["line 28", "line 29", "...", "/ echo"]);
        assert_eq!(lay_out(&t, 20, 4, 20).1, Some((3, 6)));
        t.back = 2;
        assert_eq!(text(&t, (20, 4)), ["line 26", "line 27", "line 28", "line 29"]);
        t.back = 1000;
        assert_eq!(text(&t, (20, 5)), ["/ ls", "a 2 KB   bb 2 KB", "c 2 KB", "/ volume", "volume [##########--"]);
        assert_eq!(text(&t, (60, 5))[3], "volume [##########----------] 50");
        // Whatever has the focus is in sight.
        (t.back, t.focus) = (0, Some(Place { block: 0, part: 0, choice: 2 }));
        let rows = lay_out(&t, 20, 4, 20).0;
        assert!(rows.iter().any(|r| r.first().is_some_and(|c| *c == ('c', (Ink::Normal, true, None)))));
        for width in 1..90 {
            for height in 1..12 {
                text(&t, (width, height));
            }
        }
    }

    #[test]
    fn a_menu_is_over_the_first_lines() {
        use luneo_beam_home::bar::{Entry, Hanging};
        let mut t = sample();
        t.bar.titles = ["Beam", "File"].map(String::from).into();
        let before = text(&t, (40, 12));
        assert!(!before[0].contains("Beam"));
        let entry = |name: &str, note: &str, kind| Entry { name: name.into(), note: note.into(), kind, is_on: false, ..Entry::default() };
        t.bar.open = Some(Hanging { title: 1, entries: vec![entry("Open", "Enter", Kind::Choice), entry("", "", Kind::Rule), entry("Delete", "", Kind::Choice)], mark: Some(2) });
        let (rows, cursor) = all(&t, 40, 12, 40);
        assert!(cursor.is_none() && rows[3][8].1.1 && !rows[1][8].1.1 && rows[0][7].1.1 && !rows[0][1].1.1);
        let after = text(&t, (40, 12));
        assert_eq!(after[0], " Beam  File");
        assert!(after[1][6..].starts_with("| Open  Enter |") && after[2][6..].starts_with("| ----------- |") && after[3][6..].starts_with("| Delete      |"), "{after:?}");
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
        assert!(v.show(&t, (40, 10), 40).unwrap().starts_with(ENTER));
        t.typing.push('x');
        t.cursor += 1;
        let out = v.show(&t, (40, 10), 40).unwrap();
        assert!(out.contains("echox") && !out.contains("line") && out.len() < 100, "{out:?}");
        assert!(v.show(&t, (41, 10), 40).unwrap().contains("line 29"));
    }

    #[test]
    fn screens_of_others_keep_their_colours() {
        use luneo_beam_home::Cell;
        let cell = |letter| Cell { letter, ink: 1, paper: 0, underline: false, blink: false };
        let mut cells = Cells { columns: 4, rows: 2, cells: vec![cell('♥'), cell('\u{1b}'), cell('═'), cell('漢')], colours: vec![0x000080, 0xFFFF00], cursor: Some((1, 2)), status: vec![line("keys")], open: true, ..Cells::default() };
        let mut t = Transcript { blocks: vec![Block { parts: vec![Part::Cells(cells.clone().into())], ..Block::default() }], focus: Some(Place { block: 0, part: 0, choice: 0 }), ..Transcript::default() };
        let all = text(&t, (20, 6));
        assert_eq!(all[..3], ["♥?═?", "", "keys"]);
        let out = View::default().show(&t, (20, 6), 20).unwrap();
        assert!(out.contains("\x1b[0m\x1b[38;2;255;255;0;48;2;0;0;128m♥?═?\x1b[0m") && out.ends_with("\x1b[2;3H\x1b[?25h"), "{out:?}");
        // In a terminal with too few lines the one with the cursor stays, and the keys.
        assert_eq!(text(&t, (20, 2)), ["", "keys"]);
        (cells.letters, cells.open) = (Letters::Petscii, false);
        cells.cells = vec![cell('\u{1}'), cell('\u{81}')];
        t.blocks[0].parts = vec![Part::Cells(cells.into())];
        assert_eq!(text(&t, (3, 6))[..2], ["AA", ""]);
    }
}
