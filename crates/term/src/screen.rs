//! What is in sight, what moves, and which lines changed.

use crate::font::{self, Font};
use crate::foot::Foot;
use crate::frame::{Element, Frame, Hit, Kind, mix};
use crate::layout::Pen;
use crate::{Faces, GROUND, Geometry, Strip, colour, pointer};
use alloc::{sync::Arc, vec, vec::Vec};
use flyback_home::{Bar, BarSpot, Coming, Ink, Limit, Part, Place, StatusSpot, Touch, Transcript};
use flyback_proto::Mode;

const BLINK_US: u64 = 500_000;
const BUSY_US: u64 = 200_000;
/// Squares of the sign of work.
const BUSY: usize = 3;

pub struct Screen {
    /// Of the text; with the bar there is less of it.
    geometry: Geometry,
    /// Of all of the picture.
    bare: Geometry,
    strip: Strip,
    /// The status line.
    foot: Foot,
    font: Font,
    faces: Arc<Faces>,
    frame: Frame,
    /// Keys of the lines, without what is in `over`.
    keys: Vec<u64>,
    /// Cursor, signs of work and pointer, above everything else, with their keys.
    over: Vec<(Element, u64)>,
    /// Letters in the frame without those of the cursors.
    letters: usize,
    /// Version of what was laid out, and whether what blinks was there.
    shown: Option<(u32, bool)>,
    /// What had the pointer then.
    hovered: Option<Place>,
    limited: Option<Limit>,
    /// The number of what came in then.
    came: Option<u32>,
    /// Lines from the lower margin to the end of the transcript; less than 0 if all of it fits.
    up: i32,
    scrolling: bool,
    /// The last block, and lines from its beginning to the end.
    last: Option<(usize, i32)>,
    /// Scrolling takes several pictures.
    pub smooth: bool,
    /// Tip of the mouse pointer, in pixels.
    pub pointer: Option<(i32, i32)>,
    /// What is under it, if a click does something with it.
    pub hover: Option<Place>,
    /// The transcript comes in letter by letter, and this is where it ends just now.
    pub limit: Option<Limit>,
    /// The bar is there above a text on the whole screen, too.
    pub has_bar: bool,
    /// It only stands behind something else: no menu is open.
    pub is_still: bool,
}

impl Screen {
    /// `large`: 40 columns instead of 80.
    pub fn new(mode: Mode, large: bool, faces: Arc<Faces>) -> Self {
        let geometry = Geometry::new(mode, large);
        Self {
            font: Font::new(geometry.cell, geometry.dot),
            faces,
            frame: Frame::default(),
            keys: vec![0; geometry.height],
            over: Vec::new(),
            letters: 0,
            shown: None,
            hovered: None,
            limited: None,
            came: None,
            up: 0,
            scrolling: false,
            last: None,
            smooth: true,
            pointer: None,
            hover: None,
            limit: None,
            has_bar: false,
            is_still: false,
            geometry,
            bare: geometry,
            strip: Strip::new(geometry),
            foot: Foot::new(geometry),
        }
    }

    /// From now on with these letters in screens of cells.
    pub fn set_faces(&mut self, faces: Arc<Faces>) {
        (self.faces, self.shown) = (faces, None);
    }

    /// Of all of the screen, as if there were no bar. The shell needs its `columns`.
    pub fn bare(&self) -> &Geometry {
        &self.bare
    }

    /// Call once per picture, and before `key` and `draw`. Lays out again only what a new `version`, a new picture of the guest
    /// (picture and its number) or scrolling asks for.
    pub fn show(&mut self, t: &Transcript, now_us: u64) {
        self.show_coming(t, None, now_us);
    }

    /// The same while the program with the focus comes in letter by letter.
    pub fn show_coming(&mut self, t: &Transcript, coming: Option<Coming>, now_us: u64) {
        let lit = (now_us / BLINK_US).is_multiple_of(2);
        let is_whole = t.is_whole();
        let room = self.room(t);
        if core::mem::replace(&mut self.geometry, room) != room {
            self.shown = None;
        }
        self.foot.show((!is_whole).then_some(&t.status));
        if self.is_still {
            self.strip.show((!is_whole).then_some(&Bar { open: None, ..t.bar.clone() }));
        } else {
            self.strip.show(Some(&t.bar).filter(|b| !is_whole || b.called || self.has_bar));
        }
        let new = Some((t.version, lit));
        // Without anything that blinks the clock changes nothing.
        let same = |was: (u32, bool)| Some((was.0, if self.frame.blinks { was.1 } else { lit })) == new;
        let came = coming.map(|c| c.number);
        if !self.shown.is_some_and(same) || self.scrolling || (self.hovered, self.limited, self.came) != (self.hover, self.limit, came) {
            (self.hovered, self.limited, self.came) = (self.hover, self.limit, came);
            // The cursor of what writes by itself doesn't blink.
            self.lay_out(t, coming, lit || came.is_some());
            self.shown = new;
        }
        self.lay_over(t.focus.is_none(), now_us);
    }

    /// Where the text is.
    fn room(&self, t: &Transcript) -> Geometry {
        if t.is_whole() {
            return self.bare;
        }
        let below = if t.bar.titles.is_empty() { self.bare } else { self.bare.below_bar() };
        if t.status.folder.is_empty() { below } else { below.above_status() }
    }

    /// Lines `back` can go at most: more shows nothing new. Measures everything.
    pub fn most_back(&mut self, t: &Transcript) -> usize {
        let (mut frame, geometry) = (Frame::default(), self.room(t));
        let mut pen = Pen { g: &geometry, frame: &mut frame, faces: &self.faces, lit: true, sight: i32::MAX..i32::MAX, focus: None, marked: None, hover: None, limit: self.limit, coming: None, brief: !t.status.folder.is_empty(), asks: false, found: None };
        let all = t.blocks.iter().enumerate().fold(pen.typing(t, 0), |sum, (n, block)| sum.saturating_add(pen.block(n, block, 0)));
        (all as usize).saturating_sub(geometry.view()).div_ceil(geometry.pitch)
    }

    fn lay_out(&mut self, t: &Transcript, coming: Option<Coming>, lit: bool) {
        let g = self.geometry;
        let (height, view, margin) = (g.height as i32, g.view() as i32, g.last as i32);
        self.frame.clear();
        let mut pen = Pen { g: &g, frame: &mut self.frame, faces: &self.faces, lit, sight: i32::MAX..i32::MAX, focus: t.focus, marked: t.marked, hover: self.hover, limit: self.limit, coming, brief: !t.status.folder.is_empty(), asks: false, found: None };

        // Another computer's screen, while the keys go there.
        let open = t.focus.and_then(|f| t.blocks.get(f.block)?.parts.get(f.part).map(|p| (f, pen.there(f, p))));
        if let Some((place, Part::Cells(cells))) = open
            && cells.open
        {
            pen.sight = 0..height;
            pen.whole(place, cells);
            (self.scrolling, self.last) = (false, None);
            return self.laid_out();
        }

        if let Some((place, Part::Page(page))) = open
            && page.whole
        {
            pen.sight = 0..height;
            pen.whole_page(place, page);
            (self.scrolling, self.last) = (false, None);
            return self.laid_out();
        }

        // From the end up to what is in sight: a long transcript costs no more than a short one.
        let typing = pen.typing(t, 0);
        let mut end = typing;
        let back = t.back.saturating_mul(g.pitch).min(i32::MAX as usize / 4) as i32;
        let mut needed = back + view + height;
        // Lines from the beginning of the block to the end, from the last one on.
        let mut tops: Vec<i32> = Vec::new();
        let mut focus = None;
        for (n, block) in t.blocks.iter().enumerate().rev() {
            if end >= needed && (focus.is_some() || t.focus.is_none_or(|f| n < f.block || f.block >= t.blocks.len())) {
                break;
            }
            end = end.saturating_add(pen.block(n, block, 0)).min(i32::MAX / 2);
            tops.push(end);
            if let Some(found) = pen.found.take() {
                focus = Some((end - found.start, end - found.end));
                needed = needed.max(end.saturating_add(view + height));
            }
        }

        let mut up = back;
        if let Some((top, bottom)) = focus {
            // With the line above it, if there is room: often what was typed.
            let above = (view - (top - bottom)).clamp(0, 2 * g.pitch as i32);
            up = up.min(bottom).max(top + above - view);
        }
        if tops.len() == t.blocks.len() {
            up = up.min(end - view);
        }
        // What was in sight stays where it is at first, and then moves.
        let before = self.last.filter(|(n, _)| self.smooth && *n < t.blocks.len());
        let moved = before.and_then(|(n, was)| tops.get(t.blocks.len() - 1 - n).map(|is| is - was));
        let from = moved.map_or(up, |moved| self.up.saturating_add(moved));
        let way = up.saturating_sub(from);
        self.up = if way.saturating_abs() > height {
            up
        } else {
            // Whole dots, so that an interlaced picture keeps its lines in pairs.
            let dot = g.dot as i32;
            let step = (way.abs() / 4 / dot).max(2).saturating_mul(dot).min(way.abs());
            from + step * way.signum()
        };
        self.scrolling = self.up != up;
        self.last = tops.first().map(|&top| (t.blocks.len() - 1, top));

        let first = if g.first > g.top { g.bar() as i32 } else { 0 };
        let last = if g.last > g.top { height - g.bar() as i32 } else { height };
        pen.sight = first..last;
        let end = height - margin + self.up;
        for (&top, (n, block)) in tops.iter().zip(t.blocks.iter().enumerate().rev()) {
            let y = end - top;
            if y < last {
                pen.block(n, block, y);
            }
            if y <= first {
                break;
            }
        }
        // Measuring left its place, not that on the screen.
        if self.limit.is_none() {
            (pen.frame.cursor, pen.frame.line) = (None, None);
            pen.typing(t, end - typing);
        }
        self.laid_out();
    }

    /// The keys of the lines.
    fn laid_out(&mut self) {
        let height = self.geometry.height as i32;
        self.letters = self.frame.letters.len();

        let frame = &self.frame;
        self.keys.fill(0);
        for e in &frame.elements {
            let key = frame.key(e);
            for y in e.y.max(0)..(e.y + e.height).min(height) {
                let row = if matches!(e.kind, Kind::Fill) { 0 } else { (y - e.y) as u64 };
                let line = &mut self.keys[y as usize];
                *line = mix(*line, key.wrapping_add(row));
            }
        }
    }

    fn lay_over(&mut self, typing: bool, now_us: u64) {
        let g = self.geometry;
        let (cell, letter) = (g.cell as i32, (font::DOTS * g.dot) as i32);
        self.over.clear();
        self.frame.letters.truncate(self.letters);
        let mut over: Vec<Element> = Vec::new();
        // In the line, and in a text that is written: one of them has the keys.
        // What writes by itself doesn't blink.
        let writes = self.limit.is_some() || self.came.is_some();
        for (cursor, active) in [(self.frame.cursor, typing || writes), (self.frame.writing, true)] {
            let Some((x, y, under)) = cursor else { continue };
            let on = active && (writes || (now_us / BLINK_US).is_multiple_of(2));
            if on || !active {
                over.push(Element { x, y, width: cell, height: letter, colour: colour(if active { Ink::Normal } else { Ink::Shade }), kind: Kind::Fill });
            }
            if on && under != font::SPACE {
                let start = self.frame.letters.len();
                self.frame.letters.push(under);
                over.push(Element { x, y, width: cell, height: letter, colour: GROUND, kind: Kind::Letters { start, len: 1 } });
            }
        }
        for &(x, y) in &self.frame.busy {
            let lit = (now_us / BUSY_US) as usize % BUSY;
            for i in 0..BUSY {
                let ink = if i == lit { Ink::Bright } else { Ink::Dim };
                over.push(Element { x: x + i as i32 * cell * 3 / 2, y: y + 2 * g.dot as i32, width: cell, height: 4 * g.dot as i32, colour: colour(ink), kind: Kind::Fill });
            }
        }
        if let Some(tip) = self.pointer {
            over.extend(pointer::elements(tip, &g));
        }
        let frame = &self.frame;
        self.over.extend(over.into_iter().map(|e| (e, frame.key(&e))));
    }

    fn over(&self, y: usize) -> impl Iterator<Item = &(Element, u64)> {
        self.over.iter().filter(move |(e, _)| (e.y as i64..(e.y + e.height) as i64).contains(&(y as i64)))
    }

    /// Lines with the same key look the same, in all pictures of this screen.
    pub fn key(&self, y: usize) -> u64 {
        let line = self.keys.get(y).map_or(0, |line| match self.strip.key(y) {
            0 => *line,
            strip => mix(*line, strip),
        });
        let line = match self.foot.key(y) {
            0 => line,
            foot => mix(line, foot),
        };
        // Not 0, for pages with something else on them.
        self.over(y).fold(line, |line, (e, key)| mix(line, key.wrapping_add(if matches!(e.kind, Kind::Fill) { 0 } else { (y as i32 - e.y) as u64 }))) | 1
    }

    /// Draws line `y` as 0x00RRGGBB.
    pub fn draw(&self, y: usize, line: &mut [u32]) {
        self.frame.draw_line(y as i32, &self.font, self.geometry.dot, line);
        // The pointer is above the bar, the cursor isn't.
        let is_pointer = |e: &Element| matches!(e.kind, Kind::Art { .. });
        for pointer in [false, true] {
            if pointer {
                self.foot.draw(y, line);
                self.strip.draw(y, line);
            }
            for (e, _) in self.over(y).filter(|(e, _)| is_pointer(e) == pointer) {
                self.frame.draw(e, y as i32, &self.font, self.geometry.dot, line);
            }
        }
    }

    /// What of the bar and its menu is at this pixel.
    pub fn bar(&self, x: i32, y: i32) -> Option<BarSpot> {
        self.strip.hit(x, y)
    }

    /// What of the status line is there.
    pub fn status(&self, x: i32, y: i32) -> Option<StatusSpot> {
        self.foot.hit(x, y)
    }

    /// What can be chosen at this pixel, if it isn't the bar's.
    pub fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        self.frame.hit(x, y)
    }

    /// In front of which letter of the typed line this pixel is.
    pub fn letter(&self, x: i32, y: i32) -> Option<usize> {
        self.frame.letter(x, y)
    }

    /// The place in the text that is nearest to this pixel, for marking.
    pub fn touch(&self, x: i32, y: i32) -> Option<Touch> {
        self.frame.touch(x, y)
    }

    /// Whether this is above (-1) or below (1) the text: whoever marks there wants more of it.
    pub fn beyond(&self, y: i32) -> i32 {
        let g = &self.geometry;
        (y >= (g.height - g.last) as i32) as i32 - (y < g.first as i32) as i32
    }

    /// The value of a slider that is held while the pointer is at `x`, wherever it is from top to bottom.
    pub fn slide(&self, place: Place, x: i32) -> Option<i32> {
        self.frame.spots.iter().find(|s| s.place == place).and_then(|s| s.bar).map(|b| b.value(x))
    }

    /// Whether the picture changes without a new version: call `show` for the next one, too.
    pub fn moves(&self) -> bool {
        self.scrolling
    }
}
