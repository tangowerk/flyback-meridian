//! Copying and pasting. With the left button held text is marked, wherever it stands, and letting go copies it. What a click does with a
//! thing is done when the button is let go, as nobody knows before whether it becomes a mark.

use crate::{Key, Shell, sheet, text};
use alloc::{format, string::String, vec::Vec};
use flyback_home::{Ink, Part, Place, Point, Touch, Transcript};

/// Two clicks, or three, so many microseconds one after the other at most.
const CLICKS: u64 = 400_000;
/// At the edge of the screen the text goes on by a line each time.
const EDGE: u64 = 50_000;
/// What the clipboard takes: as much as a text that is edited may have.
pub const MOST: usize = sheet::MOST;

/// The left button is held.
pub(crate) struct Grab {
    /// The block it began in, `None`: the line that is typed.
    id: Option<u32>,
    /// What was marked there at first: nothing, a word or a line.
    from: (Point, Point),
    /// The thing below it that a click does something with, and its block.
    thing: Option<(u32, Place)>,
    /// 1 to 3 clicks.
    clicks: u8,
    /// It is no click any more.
    drags: bool,
    /// When the text goes on at the edge.
    next: u64,
}

/// What so many clicks mark there. Paths and options are one word, as in other terminals; of spaces nothing is marked.
fn unit(t: &Transcript, touch: Touch, clicks: u8) -> (Point, Point) {
    let of = |from: usize, to: usize| (Point { at: from, ..touch.edge }, Point { at: to, ..touch.edge });
    let line: Vec<char> = if clicks > 1 { t.line_at(touch.edge).unwrap_or_default().chars().collect() } else { Vec::new() };
    let is_word = |c: &char| c.is_alphanumeric() || "@-./_~%+#".contains(*c);
    match (clicks, line.get(touch.letter)) {
        (3, _) => of(0, line.len()),
        (2, Some(c)) if is_word(c) => {
            let before = line[..touch.letter].iter().rev().take_while(|c| is_word(c)).count();
            let behind = line[touch.letter..].iter().take_while(|c| is_word(c)).count();
            of(touch.letter - before, touch.letter + behind)
        }
        (2, Some(c)) if !c.is_whitespace() => of(touch.letter, touch.letter + 1),
        _ => (touch.edge, touch.edge),
    }
}

/// As it can stand in the line: with its breaks, but for those at the ends, and without other signs that nobody sees.
fn for_line(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n").replace('\t', " ");
    text.trim_matches('\n').chars().filter(|c| *c == '\n' || !c.is_control()).collect()
}

impl Shell {
    /// The left button went down: at this place of the text, on this thing, and in front of this letter of the line if it is there.
    pub fn grab(&mut self, touch: Option<Touch>, thing: Option<Place>, line: Option<usize>) {
        self.grab = None;
        self.touched();
        if self.transcript().starting {
            return;
        }
        let is_button = thing.and_then(|p| self.answers.part(p)).is_some_and(|p| matches!(p, Part::Buttons(_)));
        if self.is_writing() || is_button {
            return match (line, thing) {
                (Some(cursor), _) => self.click_line(cursor),
                (None, Some(place)) => self.click(place),
                _ => (),
            };
        }
        self.answers.mark(None);
        if let Some(cursor) = line {
            self.click_line(cursor);
        }
        let thing = thing.filter(|p| self.does(*p)).and_then(|p| Some((self.answers.id(p.block)?, p)));
        let now = self.port.borrow().now;
        let clicks = match (touch, self.clicked) {
            // A click on a thing does the same each time.
            (Some(t), Some((then, last, n))) if thing.is_none() && last.is_beside(&t.edge) && last.at.abs_diff(t.edge.at) <= 1 && now < then + CLICKS => n % 3 + 1,
            _ => 1,
        };
        self.clicked = touch.map(|t| (now, t.edge, clicks));
        let from = match touch {
            Some(touch) => unit(self.transcript(), touch, clicks),
            None => {
                // Beside all text there is nothing to begin at.
                if let Some((_, place)) = thing {
                    self.click(place);
                }
                return;
            }
        };
        self.grab = Some(Grab { id: self.answers.id(from.0.block), from, thing, clicks, drags: false, next: 0 });
        if clicks > 1 {
            self.answers.mark(Some(from));
        }
    }

    /// Whether the left button may be marking: then `pull` in every turn, also if the mouse rests.
    pub fn is_grabbing(&self) -> bool {
        self.grab.is_some()
    }

    /// The pointer is there with the button held, on this thing. `beyond`: above (-1) or below (1) what is in sight.
    pub fn pull(&mut self, touch: Option<Touch>, on: Option<Place>, beyond: i32) {
        if self.bar_covers() {
            // Somebody opened a menu with a key.
            return;
        }
        let now = self.port.borrow().now;
        let (Some(g), Some(touch)) = (&mut self.grab, touch) else { return };
        // The text may have moved on meanwhile.
        let block = match g.id {
            None => Some(Point::TYPING),
            Some(id) => self.answers.index(id),
        };
        let Some(block) = block else {
            self.grab = None;
            return self.answers.mark(None);
        };
        let from = (Point { block, ..g.from.0 }, Point { block, ..g.from.1 });
        if !g.drags {
            // A hand isn't quite still when it clicks, and beside a picture all of it is one thing.
            let far = touch.edge.at.abs_diff(from.0.at) >= if g.thing.is_some() { 2 } else { 1 };
            g.drags = match touch.edge.is_beside(&from.0) {
                true => far && !(from.0.at..=from.1.at).contains(&touch.edge.at),
                false => far || g.thing.is_none_or(|(_, place)| on != Some(place)),
            };
            if !g.drags {
                return;
            }
        }
        let clicks = g.clicks;
        let goes_on = beyond != 0 && now >= g.next;
        if goes_on {
            g.next = now + EDGE;
        }
        let to = unit(self.transcript(), touch, clicks);
        self.answers.mark(Some((from.0.min(to.0), from.1.max(to.1))));
        if goes_on {
            if !self.answers.is_question() {
                // The screen would keep the focus in sight.
                self.answers.set_focus(None);
            }
            self.answers.scroll(-beyond as isize, self.columns);
        }
    }

    /// The left button went up: that copies what is marked, or it was a click.
    pub fn let_go(&mut self) {
        let Some(g) = self.grab.take() else { return };
        if g.drags {
            // The next click there is the first.
            self.clicked = None;
        }
        if g.drags || g.clicks > 1 {
            self.copy();
        } else if let Some((id, place)) = g.thing.filter(|_| !self.bar_covers())
            && let Some(block) = self.answers.index(id)
        {
            self.click(Place { block, ..place });
        }
    }

    /// Whether there was a mark. Escape and Back only take that away.
    pub(crate) fn unmark(&mut self) -> bool {
        let was = self.transcript().marked.is_some();
        self.answers.mark(None);
        was
    }

    /// Something is marked that can be copied.
    pub(crate) fn is_marked(&self) -> bool {
        match &self.port.borrow().page {
            Some(page) => page.is_marked(),
            None => self.transcript().marked.is_some_and(|(from, to)| from < to),
        }
    }

    pub(crate) fn copy(&mut self) {
        if !self.is_marked() {
            return;
        }
        let whole = {
            let mut port = self.port.borrow_mut();
            let port = &mut *port;
            match &port.page {
                Some(page) => {
                    port.clipboard = page.marked().into();
                    true
                }
                None => {
                    // As the names stand on the device's own screen.
                    let columns = if port.screen > 0 { port.screen } else { self.columns };
                    let (text, whole) = self.answers.transcript.marked_text(columns, MOST);
                    port.clipboard = text;
                    whole
                }
            }
        };
        if !whole {
            self.answers.say(text::line(Ink::Normal, "Only the first 256K of that are copied."));
        }
    }

    pub(crate) fn has_clipboard(&self) -> bool {
        !self.port.borrow().clipboard.is_empty()
    }

    /// Puts what was copied where the cursor is. Several lines stay several, and nothing runs before Enter.
    pub fn paste(&mut self) {
        let text = core::mem::take(&mut self.port.borrow_mut().clipboard);
        self.put_in(&text, "clip > file writes it down.");
        self.port.borrow_mut().clipboard = text;
    }

    /// Whether `paste_text` is for whoever has the keys now. A program and another computer get it as if it was typed.
    pub fn takes_pasted(&self) -> bool {
        !self.is_calling()
    }

    /// The same as `paste` with what is in the clipboard of a PC, whose terminal says that it wasn't typed.
    pub fn paste_text(&mut self, text: &str) {
        if self.is_reading() || self.is_before_secret() || !self.pasted.is_empty() {
            let room = MOST.saturating_sub(self.pasted.len());
            self.pasted.extend(text.chars().take(room));
            return;
        }
        self.far = true;
        if self.is_bar_open() {
            self.close_bar();
        }
        self.beside_page(|shell| shell.put_in(text, "edit takes it."));
        self.far = false;
    }

    /// A command that reads lines gets one after the other, each when it asks for it, as from every terminal. What it doesn't want goes to the line, and
    /// doesn't run by itself.
    pub(crate) fn tell_pasted(&mut self) {
        if self.pasted.is_empty() || self.is_writing() || self.answers.is_question() {
            return;
        }
        if self.is_reading() {
            // At once as far as the next line end: letter by letter a long one would take seconds, in which nothing else happens here.
            while self.is_reading() && !self.pasted.is_empty() {
                let end = self.pasted.iter().position(|c| *c == '\n');
                let mut line = self.pasted.drain(..end.unwrap_or(self.pasted.len()));
                let start: String = line.by_ref().take(self.editor.room()).collect();
                let is_cut = line.next().is_some();
                drop(line);
                if !start.is_empty() {
                    self.put_in(&start, "");
                }
                if is_cut {
                    self.answers.say(text::line(Ink::Normal, "Too long for one line: the rest of it isn't there."));
                }
                if end.is_some() {
                    self.pasted.pop_front();
                    let (is_secret, is_empty) = (self.port.borrow().secret, self.editor.is_empty());
                    if is_secret && is_empty {
                        // What stands before it in the clipboard isn't the answer.
                        continue;
                    }
                    self.press(Key::Enter);
                    if is_secret {
                        // Nor does anybody get to see what stands behind it.
                        self.pasted.clear();
                    }
                }
            }
        } else if self.job.is_none() && self.waiting.is_empty() {
            let rest: String = core::mem::take(&mut self.pasted).into_iter().collect();
            self.put_in(&rest, "edit takes it.");
        }
    }

    /// `other`: what else can be done with a long one.
    fn put_in(&mut self, new: &str, other: &str) {
        if self.transcript().starting || self.is_calling() || self.answers.is_question() || new.is_empty() {
            return;
        }
        self.touched();
        if self.is_writing() {
            let mut port = self.port.borrow_mut();
            let port = &mut *port;
            if let Some(pager) = &mut port.pager {
                pager.paste(new);
            } else if let Some(page) = &mut port.page {
                page.paste(new);
            }
            return;
        }
        let is_reading = self.is_reading();
        let text = match new {
            // It wants one line.
            all if is_reading => all.lines().next().map(for_line),
            // Far too long: no need to look at all of it.
            all => (all.len() < MOST / 8).then(|| for_line(all)),
        };
        self.leave();
        if !text.is_some_and(|text| self.editor.paste(&text)) {
            self.answers.say(text::line(Ink::Normal, format!("Too long for the line. {other}")));
        }
        self.sync();
    }

    /// The middle button: pastes, or puts the name of a thing into the line. What was just marked goes first.
    pub fn middle(&mut self, thing: Option<Place>) {
        match thing.filter(|p| !self.is_writing() && !self.is_marked() && self.name_of(*p).is_some()) {
            Some(place) => self.take_name(place),
            None => self.paste(),
        }
    }
}
