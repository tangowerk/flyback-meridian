//! The bar at the upper edge and the menu that hangs from it: above the shell's text, or alone over any other picture.

use crate::font::{self, DOTS, Font};
use crate::frame::{Element, Frame, Kind, mix};
use crate::{GROUND, Geometry, colour, pointer};
use alloc::{vec, vec::Vec};
use flyback_home::bar::{Bar, BarSpot, Hanging, Kind as Is};
use flyback_home::Ink;

/// Darker than the bar, and lighter than the shell's ground.
pub const MENU: u32 = 0x1A_1206;
/// Letters of a program's name that are left at least.
const NAME: usize = 4;

type Rect = (i32, i32, i32, i32);

pub struct Strip {
    g: Geometry,
    font: Font,
    bar: Option<Bar>,
    frame: Frame,
    /// Keys of its lines; behind them nothing is.
    keys: Vec<u64>,
    spots: Vec<(Rect, BarSpot)>,
    /// The first entry that is there, if there are more than fit.
    first: usize,
}

#[inline(never)]
fn cut(text: &str, width: usize) -> Vec<u8> {
    let mut text: Vec<u8> = text.chars().map(font::index).collect();
    if text.len() > width {
        text.truncate(width);
        if let Some(last) = text.last_mut() {
            *last = font::index('…');
        }
    }
    text
}

/// Where the titles begin and how long they are, letters between them, and whether there is room for the clock.
pub struct Row {
    /// Titles that are left out at the beginning.
    pub skip: usize,
    pub titles: Vec<(usize, usize)>,
    pub gap: usize,
    pub clock: bool,
}

/// Where the titles are, and the end of the last one. The first `skip` are left out.
fn place(skip: usize, long: &[usize], gap: usize) -> (Vec<(usize, usize)>, usize) {
    let mut at = 0;
    let mut titles = Vec::new();
    for (i, long) in long.iter().enumerate() {
        let long = if i < skip { 0 } else { *long };
        titles.push((at, long));
        at += if i < skip { 0 } else { long + gap };
    }
    (titles, at.saturating_sub(gap))
}

/// Room is made in this order: the titles come closer, a program's name is cut off, the clock goes, our own name is cut to `Fly`, and then the first titles go.
#[inline(never)]
pub fn arrange(bar: &Bar, columns: usize) -> Row {
    let mut long: Vec<usize> = bar.titles.iter().map(|t| t.chars().count()).collect();
    let clock = if bar.clock.is_empty() { 0 } else { bar.clock.chars().count() };
    let open = bar.open.as_ref().map_or(0, |o| o.title);
    for (with_clock, short) in [(true, false), (false, false), (false, true)] {
        if short && let Some(first) = long.first_mut() {
            *first = 3.min(*first);
        }
        let room = columns.saturating_sub(if with_clock && clock > 0 { clock + 1 } else { 0 });
        for gap in [3, 2, 1] {
            let (titles, end) = place(0, &long, gap);
            if end <= room {
                return Row { skip: 0, titles, gap, clock: with_clock };
            }
            if gap == 1 && bar.program && let Some((last, others)) = long.split_last() {
                let before = others.iter().map(|l| l + 1).sum::<usize>();
                if before + NAME.min(*last) <= room {
                    let mut long = long.clone();
                    long[others.len()] = room - before;
                    return Row { skip: 0, titles: place(0, &long, 1).0, gap, clock: with_clock };
                }
            }
        }
    }
    // Too narrow for all of them: those from the left on that the open one needs.
    let skip = (0..=open).find(|skip| place(*skip, &long[..(open + 1).min(long.len())], 1).1 <= columns).unwrap_or(open);
    Row { skip, titles: place(skip, &long, 1).0, gap: 1, clock: false }
}

fn entry_height(kind: Is, dot: usize) -> usize {
    if kind == Is::Rule { 5 * dot } else { 10 * dot }
}

/// The menu, if it hangs here. As a column it is drawn elsewhere.
fn hanging(bar: &Bar) -> Option<&Hanging> {
    bar.open.as_ref().filter(|_| !bar.column)
}

/// Lines of the picture down to the end of the menu that hangs from the bar, if all of it is to be seen; without a menu those of the bar.
pub fn depth(bar: &Bar, g: &Geometry) -> usize {
    let menu = hanging(bar).map_or(0, |o| o.entries.iter().map(|e| entry_height(e.kind, g.dot)).sum::<usize>() + g.rule());
    // Lower down a tube may hide it.
    (g.bar() + menu + g.top).min(g.height)
}

/// The left edge of the menu that hangs from the bar, how wide it is with its frame, and how many letters are in a line of it. `x`: where its title begins.
fn hangs(open: &Hanging, x: i32, g: &Geometry) -> (i32, i32, usize) {
    let px = |columns: usize| (columns * g.cell) as i32;
    let columns = Bar::width(&open.entries).clamp(1, g.columns);
    let whole = px(columns + 2) + 2 * g.side() as i32;
    // To the left as far as it has to, so that all of it is within the margins.
    (x.min((g.left + g.columns * g.cell) as i32 + px(1) - whole).max(g.left as i32 - px(1)), whole, columns)
}

/// Left edge of an open title's ground.
fn title_at(row: &Row, title: usize, g: &Geometry) -> i32 {
    let px = |columns: usize| (columns * g.cell) as i32;
    g.left as i32 + px(row.titles.get(title).map_or(0, |t| t.0)) - if row.gap > 1 { px(1) } else { px(1) / 2 }
}

/// Where the menu is that hangs from the bar: left, top, width and height in pixels. No more than that, if not all of it fits.
pub fn menu_place(bar: &Bar, g: &Geometry) -> Option<(i32, i32, i32, i32)> {
    let open = hanging(bar)?;
    let (x, whole, _) = hangs(open, title_at(&arrange(bar, g.columns), open.title, g), g);
    Some((x, g.bar() as i32, whole, depth(bar, g).saturating_sub(g.bar()) as i32))
}

impl Strip {
    pub fn new(geometry: Geometry) -> Self {
        Self { font: Font::new(geometry.cell, geometry.dot), g: geometry, bar: None, frame: Frame::default(), keys: Vec::new(), spots: Vec::new(), first: 0 }
    }

    /// Call it before the others, whenever something may have changed. None, or one without titles: it isn't there.
    pub fn show(&mut self, bar: Option<&Bar>) {
        let bar = bar.filter(|b| !b.titles.is_empty());
        if self.bar.as_ref() == bar {
            return;
        }
        let hangs = |b: Option<&Bar>| b.and_then(hanging).map(|o| (o.title, o.entries.len()));
        if hangs(self.bar.as_ref()) != hangs(bar) {
            self.first = 0;
        }
        self.bar = bar.cloned();
        self.frame.clear();
        self.spots.clear();
        self.keys.clear();
        let Some(bar) = bar else { return };
        self.lay_out(bar);
        let height = self.frame.elements.iter().map(|e| e.y + e.height).max().unwrap_or(0).min(self.g.height as i32);
        self.keys = vec![0; height.max(0) as usize];
        for e in &self.frame.elements {
            let key = self.frame.key(e);
            for y in e.y.max(0)..(e.y + e.height).min(height) {
                let row = if matches!(e.kind, Kind::Fill) { 0 } else { (y - e.y) as u64 };
                let line = &mut self.keys[y as usize];
                *line = mix(*line, key.wrapping_add(row));
            }
        }
        // 0 is for lines without it.
        self.keys.iter_mut().for_each(|k| *k |= 1);
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    #[inline(never)]
    fn fill(&mut self, (x, y, width, height): Rect, colour: u32) {
        self.frame.elements.push(Element { x, y, width, height, colour, kind: Kind::Fill });
    }

    #[inline(never)]
    fn write(&mut self, x: i32, y: i32, text: &[u8], colour: u32) {
        if text.is_empty() {
            return;
        }
        let start = self.frame.letters.len();
        self.frame.letters.extend(text);
        let (width, height) = ((text.len() * self.g.cell) as i32, (DOTS * self.g.dot) as i32);
        self.frame.elements.push(Element { x, y, width, height, colour, kind: Kind::Letters { start, len: text.len() } });
    }

    fn lay_out(&mut self, bar: &Bar) {
        let g = self.g;
        let px = |columns: usize| (columns * g.cell) as i32;
        let (width, height, rule, dot) = (g.width as i32, g.bar() as i32, g.rule() as i32, g.dot as i32);
        self.fill((0, 0, width, height - rule), colour(Ink::Shade));
        self.fill((0, height - rule, width, rule), colour(Ink::Normal));
        self.spots.push(((0, 0, width, height), BarSpot::Ground));
        let row = arrange(bar, g.columns);
        // Half of what is between two titles is part of either, but for that what is chosen never touches its neighbour.
        let beside = if row.gap > 1 { px(1) } else { px(1) / 2 };
        let open = hanging(bar);
        for (i, (title, &(at, long))) in bar.titles.iter().zip(&row.titles).enumerate().skip(row.skip) {
            let (x, wide) = (g.left as i32 + px(at), px(long));
            if x + wide > width {
                break;
            }
            let is_open = open.is_some_and(|o| o.title == i);
            if is_open {
                self.fill((x - beside, g.top as i32 - 2 * dot, wide + 2 * beside, 12 * dot), colour(Ink::Normal));
            }
            self.write(x, g.top as i32, &cut(title, long), if is_open { GROUND } else { colour(Ink::Bright) });
            let half = px(row.gap) / 2;
            self.spots.push(((x - half, 0, wide + 2 * half, height), BarSpot::Title(i)));
        }
        if row.clock {
            let long = bar.clock.chars().count();
            self.write(g.left as i32 + px(g.columns.saturating_sub(long)), g.top as i32, &cut(&bar.clock, long), colour(Ink::Normal));
        }
        if let Some(open) = open {
            self.hang(open, title_at(&row, open.title, &g));
        }
    }

    #[inline(never)]
    fn hang(&mut self, open: &Hanging, x: i32) {
        let g = self.g;
        let px = |columns: usize| (columns * g.cell) as i32;
        let (rule, side, dot) = (g.rule() as i32, g.side() as i32, g.dot as i32);
        let entries = &open.entries;
        let indent = Bar::indent(entries);
        let (x, whole, columns) = hangs(open, x, &g);
        let high = |i: usize| entry_height(entries[i].kind, g.dot) as i32;
        let top = g.bar() as i32;
        let room = (g.height - g.top) as i32 - top - 2 * rule;
        // As many as fit from an entry on.
        let end = |first: usize| {
            let mut left = room;
            (first..entries.len()).take_while(|i| { left -= high(*i); left >= 0 }).last().map_or(first, |l| l + 1)
        };
        let mark = open.mark.unwrap_or(self.first).min(entries.len().saturating_sub(1));
        let last_first = (0..entries.len()).find(|f| end(*f) == entries.len()).unwrap_or(0);
        self.first = self.first.min(mark).min(last_first);
        while self.first < mark && end(self.first) <= mark {
            self.first += 1;
        }
        let (first, end) = (self.first, end(self.first));
        let inner: i32 = (first..end).map(high).sum();
        self.fill((x, top - rule, whole, inner + 2 * rule), colour(Ink::Normal));
        self.fill((x + side, top, whole - 2 * side, inner), MENU);
        self.spots.push(((x, top, whole, inner + rule), BarSpot::Ground));
        let mut y = top;
        for i in first..end {
            let (entry, is_marked) = (&entries[i], open.mark == Some(i));
            let (left, wide) = (x + side, whole - 2 * side);
            if entry.kind == Is::Rule {
                self.fill((left, y + 2 * dot, wide, rule), colour(Ink::Shade));
                y += high(i);
                continue;
            }
            if is_marked {
                self.fill((left, y, wide, high(i)), colour(Ink::Normal));
            }
            let ink = |ink| if is_marked { GROUND } else { colour(ink) };
            let (from, text_y) = (left + px(1), y + dot);
            if entry.is_on {
                self.write(from, text_y, &[font::index('✓')], ink(Ink::Normal));
            }
            let note = cut(&entry.note, columns / 2);
            let name = cut(&entry.name, columns.saturating_sub(indent + if note.is_empty() { 0 } else { note.len() + 1 }));
            self.write(from + px(indent), text_y, &name, ink(if entry.kind == Is::Dim { Ink::Dim } else { Ink::Bright }));
            self.write(from + px(columns - note.len()), text_y, &note, ink(Ink::Dim));
            // There are more of them.
            if i == first && first > 0 {
                self.write(from + px(columns), text_y, &[font::index('↑')], ink(Ink::Normal));
            } else if i + 1 == end && end < entries.len() {
                self.write(from + px(columns), text_y, &[font::index('↓')], ink(Ink::Normal));
            }
            self.spots.push(((x, y, whole, high(i)), BarSpot::Entry(i)));
            y += high(i);
        }
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<BarSpot> {
        let inside = |(left, top, width, height): Rect| (left..left + width).contains(&x) && (top..top + height).contains(&y);
        self.spots.iter().rev().find(|s| inside(s.0)).map(|s| s.1)
    }

    /// Lines with the same key look the same; 0: nothing of it is there.
    pub fn key(&self, y: usize) -> u64 {
        self.keys.get(y).copied().unwrap_or(0)
    }

    /// Draws its part of line `y` over what is there.
    pub fn draw(&self, y: usize, line: &mut [u32]) {
        for e in self.frame.elements.iter().filter(|e| (e.y..e.y + e.height).contains(&(y as i32))) {
            self.frame.draw(e, y as i32, &self.font, self.g.dot, line);
        }
    }

    /// The same as 0xAARRGGBB over another picture, with the pointer. Nothing else of the line changes.
    pub fn draw_over(&self, pointer: Option<(i32, i32)>, y: usize, line: &mut [u32]) {
        // Every colour of it is more than 0, and no pixel of a page has an alpha of 0 and a colour.
        let mark = |line: &mut [u32]| line.iter_mut().filter(|p| **p >> 24 == 0 && **p != 0).for_each(|p| *p |= 0xFF00_0000);
        self.draw(y, line);
        for e in pointer.iter().flat_map(|tip| pointer::elements(*tip, &self.g)).filter(|e| (e.y..e.y + e.height).contains(&(y as i32))) {
            self.frame.draw(&e, y as i32, &self.font, self.g.dot, line);
        }
        mark(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::String;

    fn bar(program: Option<&str>, clock: &str) -> Bar {
        let titles = ["Flyback", "File", "Edit", "View", "Apps"].into_iter().chain(program).map(String::from).collect();
        Bar { titles, program: program.is_some(), clock: clock.into(), ..Bar::default() }
    }

    #[test]
    fn titles_make_room() {
        let of = |program, columns| {
            let row = arrange(&bar(program, "18:52"), columns);
            assert!(row.skip > 0 || row.titles.last().unwrap().0 + row.titles.last().unwrap().1 + if row.clock { 6 } else { 0 } <= columns);
            (row.gap, row.titles.last().unwrap().1, row.clock, row.skip)
        };
        assert_eq!((of(Some("Giana Sisters"), 80), of(None, 40)), ((3, 13, true, 0), (2, 4, true, 0)));
        assert_eq!((of(Some("Hex"), 40), of(Some("Giana Sisters"), 40)), ((1, 3, true, 0), (1, 6, true, 0)));
        assert_eq!((of(None, 24), of(Some("Giana Sisters"), 30)), ((1, 4, false, 0), (1, 6, false, 0)));
        let mut narrow = bar(Some("Galaga"), "");
        narrow.open = Some(Hanging { title: 5, ..Hanging::default() });
        let row = arrange(&narrow, 24);
        assert_eq!((row.skip, row.titles[5]), (2, (15, 6)));
    }

    #[test]
    fn tells_where_its_menu_is() {
        use flyback_home::bar::Entry;
        for mode in ["576i50", "240p60-256", "720p50"] {
            let g = Geometry::new(flyback_proto::Mode::from_name(mode).unwrap(), false);
            let mut bar = bar(Some("Hex"), "18:52");
            assert_eq!(menu_place(&bar, &g), None);
            for (title, many) in [(0, 3), (5, 3), (5, 60)] {
                let entry = |i| Entry { name: alloc::format!("Entry number {i}"), note: "Alt+F4".into(), ..Entry::default() };
                bar.open = Some(Hanging { title, entries: (0..many).map(entry).collect(), ..Hanging::default() });
                let mut strip = Strip::new(g);
                strip.show(Some(&bar));
                let (x, y, width, height) = menu_place(&bar, &g).unwrap();
                let ground = strip.frame.elements.iter().find(|e| e.colour == MENU).unwrap();
                assert!(x < ground.x && ground.x + ground.width < x + width && y == ground.y && ground.y + ground.height <= y + height, "{mode} {title} {many}");
            }
        }
    }
}
