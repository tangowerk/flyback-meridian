//! The status line at the lower edge: where one is, what plays, what one should know, and the time.

use crate::font::{self, DOTS, Font};
use crate::frame::{Element, Frame, Kind, mix};
use crate::{GROUND, Geometry, colour};
use alloc::{string::String, vec, vec::Vec};
use flyback_home::{Ink, Playing, Status, StatusSpot};

/// Letters between two things.
const GAP: usize = 3;
/// Columns of the bar that says how far a song is.
pub const SONG_BAR: usize = 10;
/// A title is cut off down to this before something else goes, and the folder.
const TITLE: usize = 10;
const FOLDER: usize = 14;

type Rect = (i32, i32, i32, i32);

pub struct Foot {
    g: Geometry,
    font: Font,
    status: Option<Status>,
    frame: Frame,
    /// Of the lines from `top` on.
    keys: Vec<u64>,
    spots: Vec<(Rect, StatusSpot)>,
}

/// Where everything is, in letters from the left margin.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub folder: String,
    /// Where the song is, its title, and whether there is room for its bar.
    pub song: Option<(usize, String, bool)>,
    /// The notes that fit, each with its place.
    pub notes: Vec<(usize, String)>,
    pub clock: usize,
}

fn cut(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.into();
    }
    text.chars().take(width.saturating_sub(1)).chain((width > 0).then_some('…')).collect()
}

/// A path in so many letters: its beginning and its end say most, so what is between them goes first.
fn short(path: &str, width: usize) -> String {
    if path.chars().count() <= width {
        return path.into();
    }
    let parts: Vec<&str> = path.split('/').collect();
    // `/games/c64/demos/new` has an empty one before the first slash, `~/texts` doesn't.
    let first = if path.starts_with('/') { 2 } else { 1 };
    for head in [parts.get(..first).map(|p| p.join("/")), None] {
        for from in first..parts.len() {
            let text = alloc::format!("{}…/{}", head.as_ref().map_or(String::new(), |h| alloc::format!("{h}/")), parts[from..].join("/"));
            if text.chars().count() <= width {
                return text;
            }
        }
    }
    cut(parts.last().unwrap_or(&""), width)
}

/// Everything that there is room for. What goes first when there isn't: a long title is cut off, the song's bar goes, a long path is made short, then
/// the title again, the notes from the last one on, and the title. The folder and the clock stay.
pub fn arrange(s: &Status, columns: usize) -> Row {
    let count = |t: &str| t.chars().count();
    let (clock, song) = (count(&s.clock), s.playing.as_ref());
    let mut row = Row { clock: columns - clock.min(columns), ..Row::default() };
    let (mut folder, mut title, mut notes) = (count(&s.folder), song.map_or(0, |p| count(&p.title)), s.notes.len());
    let mut bar = song.is_some_and(|p| p.all > 0);
    // The sign, the title and the bar.
    let of_song = |title: usize, bar: bool| if song.is_none() { 0 } else { GAP + 1 + if title > 0 { 1 + title } else { 0 } + if bar { 1 + SONG_BAR } else { 0 } };
    let missing = |folder: usize, title: usize, bar: bool, notes: usize| {
        let clock = if clock > 0 { GAP + clock } else { 0 };
        (folder + of_song(title, bar) + s.notes[..notes].iter().map(|n| GAP + count(n)).sum::<usize>() + clock).saturating_sub(columns)
    };
    let less = |now: usize, least: usize, missing: usize| now.min(least.max(now.saturating_sub(missing)));
    title = less(title, 2 * TITLE, missing(folder, title, bar, notes));
    bar &= missing(folder, title, bar, notes) == 0;
    folder = less(folder, FOLDER, missing(folder, title, bar, notes));
    title = less(title, TITLE, missing(folder, title, bar, notes));
    while notes > 0 && missing(folder, title, bar, notes) > 0 {
        notes -= 1;
    }
    if missing(folder, title, bar, notes) > 0 {
        title = 0;
    }
    folder = less(folder, 1, missing(folder, title, bar, notes));
    row.folder = short(&s.folder, folder);
    // The others stand before the clock, the first note next to the song.
    let mut at = if clock > 0 { row.clock } else { columns + GAP };
    for note in s.notes[..notes].iter().rev() {
        at = at.saturating_sub(GAP + count(note));
        row.notes.push((at, note.clone()));
    }
    row.song = song.map(|p| (at.saturating_sub(of_song(title, bar)), cut(&p.title, title), bar));
    row
}

impl Foot {
    pub fn new(geometry: Geometry) -> Self {
        Self { font: Font::new(geometry.cell, geometry.dot), g: geometry, status: None, frame: Frame::default(), keys: Vec::new(), spots: Vec::new() }
    }

    /// The first of its lines: as high as the bar it is, from the lower edge on.
    fn top(&self) -> usize {
        self.g.height - self.g.bar()
    }

    /// Call it before the others, whenever something may have changed. None, or one without a folder: it isn't there.
    pub fn show(&mut self, status: Option<&Status>) {
        let status = status.filter(|s| !s.folder.is_empty());
        if self.status.as_ref() == status {
            return;
        }
        self.status = status.cloned();
        self.frame.clear();
        self.spots.clear();
        self.keys.clear();
        let Some(status) = status else { return };
        self.lay_out(status);
        let top = self.top() as i32;
        self.keys = vec![0; self.g.bar()];
        for e in &self.frame.elements {
            let key = self.frame.key(e);
            for y in e.y..e.y + e.height {
                let row = if matches!(e.kind, Kind::Fill) { 0 } else { (y - e.y) as u64 };
                if let Some(line) = self.keys.get_mut((y - top) as usize) {
                    *line = mix(*line, key.wrapping_add(row));
                }
            }
        }
        // 0 is for lines without it.
        self.keys.iter_mut().for_each(|k| *k |= 1);
    }

    fn fill(&mut self, (x, y, width, height): Rect, colour: u32) {
        self.frame.elements.push(Element { x, y, width, height, colour, kind: Kind::Fill });
    }

    fn write(&mut self, column: usize, y: i32, text: &str, colour: u32) {
        let start = self.frame.letters.len();
        self.frame.letters.extend(text.chars().map(font::index));
        let (len, cell) = (self.frame.letters.len() - start, self.g.cell);
        let (x, width, height) = ((self.g.left + column * cell) as i32, (len * cell) as i32, (DOTS * self.g.dot) as i32);
        self.frame.elements.push(Element { x, y, width, height, colour, kind: Kind::Letters { start, len } });
    }

    fn lay_out(&mut self, status: &Status) {
        let g = self.g;
        let (top, width, rule) = (self.top() as i32, g.width as i32, g.rule() as i32);
        let row = arrange(status, g.columns);
        let height = g.height as i32 - top;
        let y = (g.height - g.top - DOTS * g.dot) as i32;
        self.fill((0, top + rule, width, height - rule), colour(Ink::Shade));
        self.fill((0, top, width, rule), colour(Ink::Normal));
        self.spots.push(((0, top, width, height), StatusSpot::Ground));
        self.write(0, y, &row.folder, colour(Ink::Bright));
        if let (Some((at, title, bar)), Some(playing)) = (&row.song, &status.playing) {
            self.song(playing, (*at, title, *bar), y, (top, height));
        }
        for (at, note) in &row.notes {
            self.write(*at, y, note, colour(Ink::Normal));
        }
        self.write(row.clock, y, &status.clock, colour(Ink::Normal));
    }

    fn song(&mut self, playing: &Playing, (at, title, bar): (usize, &str, bool), y: i32, (top, height): (i32, i32)) {
        let g = self.g;
        let px = |columns: usize| (g.left + columns * g.cell) as i32;
        let (cell, dot, long) = (g.cell as i32, g.dot as i32, title.chars().count());
        self.write(at, y, if playing.paused { "‖" } else { "▶" }, colour(Ink::Bright));
        self.write(at + 2, y, title, colour(if playing.paused { Ink::Dim } else { Ink::Normal }));
        let end = at + 2 + long + if bar { 1 + SONG_BAR } else { 0 };
        if bar {
            let (x, whole) = (px(at + 3 + long), SONG_BAR as i32 * cell);
            // In steps of two pixels: no need to draw it again all the time.
            let along = (whole as i64 * playing.at.min(playing.all) as i64 / playing.all.max(1) as i64) as i32 / 2 * 2;
            self.fill((x, y + 2 * dot, whole, 3 * dot), GROUND);
            self.fill((x, y + 2 * dot, along, 3 * dot), colour(Ink::Normal));
        }
        self.spots.push(((px(at + 2) - cell / 2, top, px(end) - px(at + 2) + cell, height), StatusSpot::Song));
        self.spots.push(((px(at) - cell, top, cell * 5 / 2, height), StatusSpot::Pause));
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<StatusSpot> {
        let inside = |(left, top, width, height): Rect| (left..left + width).contains(&x) && (top..top + height).contains(&y);
        self.spots.iter().rev().find(|s| inside(s.0)).map(|s| s.1)
    }

    /// Lines with the same key look the same; 0: nothing of it is there.
    pub fn key(&self, y: usize) -> u64 {
        y.checked_sub(self.top()).and_then(|y| self.keys.get(y)).copied().unwrap_or(0)
    }

    /// Draws its part of line `y` over what is there.
    pub fn draw(&self, y: usize, line: &mut [u32]) {
        for e in self.frame.elements.iter().filter(|e| (e.y..e.y + e.height).contains(&(y as i32))) {
            self.frame.draw(e, y as i32, &self.font, self.g.dot, line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(folder: &str, title: &str, notes: &[&str]) -> Status {
        let playing = (!title.is_empty()).then(|| Playing { title: title.into(), paused: false, at: 10, all: 100 });
        Status { folder: folder.into(), playing, notes: notes.iter().map(|n| String::from(*n)).collect(), clock: "18:52".into() }
    }

    /// As it stands there, with the bar as `#`.
    fn row(s: &Status, columns: usize) -> String {
        let row = arrange(s, columns);
        let mut all = vec![' '; columns];
        let mut put = |at: usize, text: &str| text.chars().enumerate().for_each(|(i, c)| {
            assert_eq!(all[at + i], ' ', "{row:?}");
            all[at + i] = c;
        });
        put(0, &row.folder);
        if let Some((at, title, bar)) = &row.song {
            put(*at, "▶");
            put(at + 2, title);
            if *bar {
                put(at + 3 + title.chars().count(), &"#".repeat(SONG_BAR));
            }
        }
        row.notes.iter().for_each(|(at, n)| put(*at, n));
        put(row.clock, &s.clock);
        all.into_iter().collect()
    }

    #[test]
    fn what_matters_most_stays() {
        let s = status("/usb/STICK/music/modules/1992", "Lizardking - Doskpop", &["exit 1", "2 open"]);
        for (columns, want) in [
            (91, "/usb/STICK/music/modules/1992   ▶ Lizardking - Doskpop ##########   exit 1   2 open   18:52"),
            (80, "/usb/STICK/music/modules/1992   ▶ Lizardking - Doskpop   exit 1   2 open   18:52"),
            (65, "/usb/…/1992      ▶ Lizardking - Doskpop   exit 1   2 open   18:52"),
            (53, "/usb/…/1992             ▶ Lizardkin…   exit 1   18:52"),
            (40, "/usb/…/1992         ▶ Lizardkin…   18:52"),
            (32, "/usb/…/1992            ▶   18:52"),
        ] {
            assert_eq!(row(&s, columns), want);
        }
    }

    #[test]
    fn paths_are_made_short() {
        let of = |width| short("/games/c64/demos/new", width);
        assert_eq!([of(20), of(19), of(14), of(12), of(5), of(3), of(2)], ["/games/c64/demos/new", "/games/…/demos/new", "/games/…/new", "/games/…/new", "…/new", "new", "n…"]);
        assert_eq!((short("~/texts/letters/old", 12), short("/", 1)), ("~/…/old".into(), "/".into()));
    }

    #[test]
    fn it_fits_whatever_it_says() {
        for columns in 20..100 {
            for folder in ["~", "/usb/STICK/music/modules/1992", "/nothing that has ever had so long a name"] {
                for title in ["", "Hex", "A Song for the Lighthouse Keeper"] {
                    for notes in [&[][..], &["exit 127", "3 open", "warm"]] {
                        let s = status(folder, title, notes);
                        // `put` sees whether two of them are at one place.
                        assert!(row(&s, columns).ends_with(" 18:52"), "{s:?}");
                    }
                }
            }
        }
    }
}
