//! The transcript, and what the things in it stand for.

use crate::{
    path,
    slow::{Own, Slow},
    streams::LONGEST,
    text,
    tube::{Pace, Tube},
    work::{Out, Target},
};
use alloc::{format, string::String, sync::Arc, vec, vec::Vec};
use flyback_home::{Block, Cell, Cells, Guest, Ink, Item, Limit, Line, Open, Page, Part, Place, Point, Stands, Transcript, World, grid_columns};

#[derive(Clone, Debug)]
pub enum Means {
    Nothing,
    /// One for each choice.
    Targets(Vec<Target>),
    Setting(String),
    /// Buttons that a command waits for.
    Answer,
    Guest(Card),
    /// One of the shell's own that stands still, by its number.
    Program(u32),
}

/// What is known of a guest that is shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    /// The number it has while it is open.
    pub id: Option<u32>,
    /// What was started.
    pub path: Option<String>,
    /// It is the one that is there now, otherwise only its line.
    pub live: bool,
    /// Not live, but open: what `go` calls it.
    pub open: Option<String>,
}

/// What belongs to a block and isn't drawn.
struct Live {
    id: u32,
    means: Vec<Means>,
    /// The thing whose choice led here.
    origin: Option<(u32, Place)>,
    /// The last part says how far the command is.
    status: bool,
    /// Its command emptied the screen: without anything after that nothing stays of it.
    cleared: bool,
    /// That all of it needs, by and large.
    bytes: usize,
}

/// What was in the block of a program that stands still.
pub struct Laid {
    block: Block,
    means: Vec<Means>,
    status: bool,
    cleared: bool,
    bytes: usize,
    /// Part and choice.
    focus: Option<(usize, usize)>,
}

/// The button with which everything stays as it is.
fn stays(buttons: &[String]) -> usize {
    const ALL: [&str; 11] = ["No", "Keep", "Not now", "Leave them here", "Keep it open", "Keep it", "Another name", "Go on editing", "Leave it out", "Stop", "Go on"];
    ALL.iter().find_map(|no| buttons.iter().position(|b| b == no)).unwrap_or(0)
}

/// Bytes that a part needs, by and large.
fn weight(part: &Part) -> usize {
    100 + match part {
        Part::Text(lines) => lines.iter().map(text::bytes).sum(),
        // What each stands for has its path.
        Part::Items(items) => items.iter().map(|i| 2 * i.name.len() + i.note.len() + size_of::<Item>() + size_of::<Target>()).sum(),
        Part::Buttons(names) => names.iter().map(|n| n.len() + size_of::<String>() + size_of::<Target>()).sum(),
        Part::Guest { title, lines, .. } => title.len() + lines.iter().map(text::bytes).sum::<usize>(),
        Part::Slider { name, .. } => name.len(),
        Part::Cells(cells) => cells.cells.len() * size_of::<Cell>() + cells.photo.as_ref().map_or(0, |p| p.dots.len()) + cells.status.iter().map(text::bytes).sum::<usize>(),
        // One at a time, and as much of it as a screen shows.
        Part::Page(_) => 0,
    }
}

const MOST_BLOCKS: usize = 100;
/// Lines and things of all blocks together.
const MOST: usize = 6000;
/// Lines of one text.
const MOST_LINES: usize = 2000;
/// Bytes of one block, and of all.
const MOST_TEXT: usize = 512 << 10;
const MOST_BYTES: usize = 4 << 20;
/// Parts of one block.
const MOST_PARTS: usize = 200;

#[derive(Default)]
pub struct Answers {
    /// The line that runs isn't the person's own.
    pub is_careful: bool,
    pub transcript: Transcript,
    live: Vec<Live>,
    next_id: u32,
    /// The block whose sliders are looked at next.
    refresh: usize,
    /// Parts of a block went away, so that the others are at other places.
    pub shifted: bool,
    /// Blocks that went away: to free a big one takes time, so it is one a turn.
    gone: Vec<Block>,
    /// The version that `bound` saw last.
    bounded: u32,
    pub slow: Slow,
    pub tube: Tube,
}

impl Answers {
    pub fn change(&mut self) -> &mut Transcript {
        self.transcript.version = self.transcript.version.wrapping_add(1);
        &mut self.transcript
    }

    pub fn line(&mut self, folder: String, typing: String, cursor: usize, hint: String) {
        let t = &self.transcript;
        if (&t.folder, &t.typing, t.cursor, &t.hint) != (&folder, &typing, cursor, &hint) {
            let is_other = (&t.folder, &t.typing) != (&folder, &typing);
            let t = self.change();
            (t.folder, t.typing, t.cursor, t.hint) = (folder, typing, cursor, hint);
            if is_other && t.marked.is_some_and(|(_, to)| to.block == Point::TYPING) {
                t.marked = None;
            }
        }
    }

    pub fn mark(&mut self, marked: Option<(Point, Point)>) {
        if self.transcript.marked != marked {
            self.change().marked = marked;
        }
    }

    /// Other text than what was marked is there now.
    fn unmark(&mut self, block: usize) {
        if self.transcript.marked.is_some_and(|(from, to)| from.block <= block && block <= to.block) {
            self.mark(None);
        }
    }

    pub fn set_focus(&mut self, focus: Option<Place>) {
        if self.transcript.focus != focus {
            self.change().focus = focus;
        }
    }

    pub fn set_back(&mut self, back: usize) {
        if self.transcript.back != back {
            self.change().back = back;
        }
    }

    /// About as many lines as there are at most.
    fn height(&self, columns: usize) -> usize {
        let wrapped = |lines: &[Line]| lines.iter().map(|l| l.iter().map(|s| s.text.chars().count()).sum::<usize>().div_ceil(columns).max(1)).sum::<usize>();
        let part = |p: &Part| match p {
            Part::Text(lines) => wrapped(lines),
            Part::Items(items) => items.len().div_ceil(grid_columns(items, columns)),
            Part::Slider { .. } | Part::Buttons(_) => 2,
            Part::Guest { .. } => 10,
            Part::Page(page) => page.rows.len() + page.status.len() + 2,
            Part::Cells(cells) => cells.rows + 1,
        };
        let typed = |b: &Block| b.typed.as_ref().map_or(0, |t| t.len() / columns + t.matches('\n').count());
        self.transcript.blocks.iter().map(|b| 2 + typed(b) + b.parts.iter().map(part).sum::<usize>()).sum()
    }

    pub fn scroll(&mut self, lines: isize, columns: usize) {
        let back = self.transcript.back.saturating_add_signed(lines);
        self.set_back(if lines > 0 { back.min(self.height(columns)) } else { back });
    }

    fn push(&mut self, block: Block, origin: Option<(u32, Place)>) -> u32 {
        self.next_id += 1;
        let means = vec![Means::Nothing; block.parts.len()];
        let bytes = block.typed.as_ref().map_or(0, String::len);
        self.live.push(Live { id: self.next_id, means, origin, status: false, cleared: false, bytes });
        self.change().blocks.push(block);
        self.next_id
    }

    /// A block for a line that begins to work.
    pub fn begin(&mut self, folder: &str, line: &str, origin: Option<(u32, Place)>) -> u32 {
        self.push(Block { folder: folder.into(), typed: Some(line.into()), parts: vec![], busy: true }, origin)
    }

    /// The same for what nobody has typed.
    pub fn goes_on(&mut self) -> u32 {
        self.push(Block { busy: true, ..Block::default() }, None)
    }

    /// The system says something by itself.
    pub fn say(&mut self, line: Line) {
        self.push(Block { parts: vec![Part::Text(vec![line])], ..Block::default() }, None);
    }

    /// The next line of how the start went, all in one block.
    pub fn report(&mut self, line: Line) {
        match self.live.last().map(|l| l.id) {
            Some(id) => self.add_line(id, line),
            None => self.say(line),
        }
    }

    pub fn starting(&mut self, starting: bool) {
        self.change().starting = starting;
    }

    pub fn id(&self, block: usize) -> Option<u32> {
        self.live.get(block).map(|l| l.id)
    }

    pub fn index(&self, id: u32) -> Option<usize> {
        self.live.iter().position(|l| l.id == id)
    }

    fn add(&mut self, id: u32, part: Part, means: Means) {
        let Some(i) = self.index(id) else { return };
        self.drop_status(i);
        self.live[i].means.push(means);
        self.live[i].bytes += weight(&part);
        self.change().blocks[i].parts.push(part);
    }

    /// Its parts from this one on go away.
    fn cut(&mut self, block: usize, first: usize) {
        let parts = &mut self.change().blocks[block].parts;
        let gone: usize = parts.iter().skip(first).map(weight).sum();
        parts.truncate(first);
        let live = &mut self.live[block];
        live.means.truncate(first);
        live.bytes = live.bytes.saturating_sub(gone);
    }

    fn drop_status(&mut self, i: usize) {
        if core::mem::take(&mut self.live[i].status) {
            let first = self.live[i].means.len().saturating_sub(1);
            self.cut(i, first);
        }
    }

    fn add_buttons(&mut self, id: u32, lines: Vec<(String, String)>) {
        let (names, lines): (Vec<String>, Vec<Target>) = lines.into_iter().map(|(n, l)| (n, Target::Line(l))).unzip();
        self.add(id, Part::Buttons(names), Means::Targets(lines));
    }

    pub fn add_line(&mut self, id: u32, line: Line) {
        self.add_lines(id, vec![line]);
    }

    /// `behind`: on the last line, if there is one.
    pub fn add_words(&mut self, id: u32, mut line: Line, behind: bool) {
        let Some(i) = self.index(id) else { return };
        let last = self.change().blocks[i].parts.last_mut().filter(|_| behind);
        // A line that never ends goes on in the next one.
        let room = |l: &&mut Line| text::bytes(l) + text::bytes(&line) <= LONGEST + size_of::<Line>() * 8;
        match last.and_then(|p| if let Part::Text(lines) = p { lines.last_mut() } else { None }).filter(room) {
            Some(last) => {
                let bytes = text::bytes(&line);
                // Letters that come one by one are one piece.
                match (last.last_mut(), &line[..]) {
                    (Some(end), [new]) if end.ink == new.ink => end.text += &new.text,
                    _ => last.append(&mut line),
                }
                self.live[i].bytes += bytes;
            }
            None => self.add_line(id, line),
        }
    }

    fn add_lines(&mut self, id: u32, new: Vec<Line>) {
        let Some(i) = self.index(id) else { return };
        self.drop_status(i);
        let new: Vec<Line> = new.into_iter().flat_map(|l| text::cut(l, LONGEST)).collect();
        let mut bytes = self.live[i].bytes + new.iter().map(text::bytes).sum::<usize>();
        if !matches!(self.transcript.blocks[i].parts.last(), Some(Part::Text(_))) {
            self.add(id, Part::Text(Vec::new()), Means::Nothing);
        }
        if let Some(Part::Text(lines)) = self.change().blocks[i].parts.last_mut() {
            lines.extend(new);
            let (mut old, many) = (0, lines.len().saturating_sub(MOST_LINES));
            while old < many || bytes > MOST_TEXT && old + 1 < lines.len() {
                bytes = bytes.saturating_sub(text::bytes(&lines[old]));
                old += 1;
            }
            lines.drain(..old);
            if old > 0 {
                self.slow.drained(id, self.transcript.blocks[i].parts.len() - 1, old);
                self.unmark(i);
            }
        }
        self.live[i].bytes = bytes;
    }

    pub fn publish(&mut self, id: u32, out: Out, world: &mut dyn World) {
        match out {
            Out::Lines(lines) => self.add_lines(id, lines),
            Out::More(line) => self.add_words(id, line, true),
            Out::Items { items, targets } => self.add(id, Part::Items(items), Means::Targets(targets)),
            Out::Slider(name) => {
                if let Some(s) = world.setting(&name) {
                    self.add(id, Part::Slider { name: name.clone(), value: s.value, min: s.min, max: s.max }, Means::Setting(name));
                }
            }
            Out::Question { text, buttons } => {
                self.add_line(id, text::line(Ink::Normal, text));
                self.add(id, Part::Buttons(buttons), Means::Answer);
                self.focus_question();
            }
            Out::Buttons(lines) => self.add_buttons(id, lines),
            Out::Status(words) => {
                self.add(id, Part::Text(vec![text::line(Ink::Dim, words)]), Means::Nothing);
                if let Some(i) = self.index(id) {
                    self.live[i].status = true;
                }
            }
            Out::Clear => {
                self.clear(Some(id));
                if let Some(i) = self.index(id) {
                    let live = &mut self.live[i];
                    (live.status, live.cleared) = (false, true);
                    live.means.clear();
                    live.bytes = 0;
                    self.change().blocks[i].parts.clear();
                }
            }
            Out::Started { id: guest, title, path } => {
                self.behind(true);
                let path = path.or_else(|| self.path_of(&title));
                self.add(id, Part::Guest { title, stands: Stands::Here, lines: vec![] }, Means::Guest(Card { id: guest, path, live: true, open: None }));
            }
            Out::Cells(cells) => self.cells(id, cells),
            Out::Left => {
                if let Some(i) = self.index(id) {
                    self.drop_page(i);
                }
            }
            // The shell's own.
            Out::Folder(_) => (),
        }
    }

    /// What is in sight of the text that the command of a block has open. It takes the place of a question that was answered.
    pub fn page(&mut self, id: u32, page: Page) {
        let Some(block) = self.index(id) else { return };
        let part = match self.page_of(block) {
            Some(part) => part,
            None => {
                self.add(id, Part::Page(Page::default()), Means::Nothing);
                self.transcript.blocks[block].parts.len() - 1
            }
        };
        let asked = self.is_question();
        let b = &mut self.change().blocks[block];
        // The page says itself how it goes on.
        b.busy = false;
        b.parts[part] = Part::Page(page);
        if !asked {
            self.cut(block, part + 1);
            self.set_focus(Some(Place { block, part, choice: 0 }));
            self.set_back(0);
        }
    }

    fn page_of(&self, block: usize) -> Option<usize> {
        self.transcript.blocks[block].parts.iter().rposition(|p| matches!(p, Part::Page(_)))
    }

    /// Nothing stays of a text that was open, nor of what was asked about it.
    fn drop_page(&mut self, block: usize) {
        if let Some(part) = self.page_of(block) {
            self.cut(block, part);
            self.set_focus(None);
        }
    }

    /// The screen of another computer, instead of what it showed before. While it is open what was asked and answered below goes away.
    fn cells(&mut self, id: u32, cells: Arc<Cells>) {
        let Some(block) = self.index(id) else { return };
        self.drop_status(block);
        let open = cells.open;
        let part = match self.transcript.blocks[block].parts.iter().rposition(|p| matches!(p, Part::Cells(_))) {
            Some(part) => part,
            None => {
                // Enter calls again.
                let line = self.transcript.blocks[block].typed.clone().unwrap_or_default();
                self.add(id, Part::Cells(cells.clone()), Means::Targets(vec![Target::Line(line)]));
                self.transcript.blocks[block].parts.len() - 1
            }
        };
        self.put(Place { block, part, choice: 0 }, Part::Cells(cells));
        if open {
            self.cut(block, part + 1);
            self.set_back(0);
        }
        self.set_focus(open.then_some(Place { block, part, choice: 0 }));
    }

    /// The command of a block ended.
    pub fn finish(&mut self, id: u32, lead: bool, idle: bool) {
        let Some(i) = self.index(id) else { return };
        self.drop_status(i);
        self.drop_question();
        self.drop_page(i);
        self.change().blocks[i].busy = false;
        if self.live[i].cleared && self.transcript.blocks[i].parts.is_empty() {
            self.live.remove(i);
            self.change().blocks.remove(i);
            self.mark(None);
            return self.set_focus(None);
        }
        let first = self.places().into_iter().find(|p| p.block == i);
        let slider = matches!(self.transcript.blocks[i].parts[..], [Part::Slider { .. }]);
        // Not if somebody went elsewhere in between.
        if self.transcript.focus.is_none() && idle && (lead || slider) {
            self.set_focus(first);
        }
    }

    pub fn question(&self) -> Option<Place> {
        let find = |l: &Live| l.means.iter().position(|m| matches!(m, Means::Answer));
        self.live.iter().enumerate().rev().find_map(|(block, l)| find(l).map(|part| Place { block, part, choice: 0 }))
    }

    pub fn is_question(&self) -> bool {
        self.question().is_some()
    }

    pub fn focus_question(&mut self) {
        let place = self.question().map(|p| match self.part(p) {
            // Whoever only presses Enter loses nothing.
            Some(Part::Buttons(names)) if self.is_careful => Place { choice: stays(names), ..p },
            _ => p,
        });
        self.set_focus(place);
        self.set_back(0);
    }

    fn drop_question(&mut self) {
        if let Some(p) = self.question() {
            self.replace(p, vec![], Means::Nothing);
        }
    }

    /// Instead of what is there.
    fn put(&mut self, p: Place, part: Part) {
        let new = weight(&part);
        let old = core::mem::replace(&mut self.change().blocks[p.block].parts[p.part], part);
        let live = &mut self.live[p.block];
        live.bytes = (live.bytes + new).saturating_sub(weight(&old));
    }

    fn replace(&mut self, p: Place, lines: Vec<Line>, means: Means) {
        self.live[p.block].means[p.part] = means;
        self.put(p, Part::Text(lines));
        self.set_focus(None);
    }

    /// The buttons make place for what was chosen.
    pub fn answered(&mut self, p: Place) {
        let Some(Part::Buttons(names)) = self.part(p) else { return };
        let chosen = names.get(p.choice).cloned().unwrap_or_default();
        self.replace(p, vec![text::line(Ink::Dim, chosen)], Means::Nothing);
    }

    /// The button of an open question that starts with this letter.
    pub fn button_for(&self, c: char) -> Option<Place> {
        let p = self.question().filter(|q| self.transcript.focus.is_some_and(|f| (f.block, f.part) == (q.block, q.part)))?;
        let Some(Part::Buttons(names)) = self.part(p) else { return None };
        let choice = names.iter().position(|n| n.chars().next().is_some_and(|n| path::low(n) == path::low(c)))?;
        Some(Place { choice, ..p })
    }

    pub fn clear(&mut self, busy: Option<u32>) {
        let keep = busy.and_then(|id| self.index(id)).map(|i| (self.live.remove(i), self.transcript.blocks.remove(i)));
        self.live.clear();
        self.mark(None);
        let blocks = core::mem::take(&mut self.change().blocks);
        self.gone.extend(blocks);
        if let Some((live, block)) = keep {
            self.live.push(live);
            self.transcript.blocks.push(block);
        }
        self.set_focus(None);
        self.set_back(0);
        if self.is_question() {
            self.focus_question();
        }
    }

    pub fn part(&self, p: Place) -> Option<&Part> {
        self.transcript.blocks.get(p.block)?.parts.get(p.part)
    }

    pub fn means(&self, p: Place) -> Option<&Means> {
        self.live.get(p.block)?.means.get(p.part)
    }

    pub fn is_there(&self, p: Place) -> bool {
        p.choice < self.choices(p)
    }

    /// False: there is nothing to choose.
    pub fn choose(&mut self, p: Place) -> bool {
        let there = self.is_there(p);
        if there {
            self.set_focus(Some(p));
        }
        there
    }

    /// The thing a block was made for, if it is still there.
    pub fn origin(&self, block: usize) -> Option<Place> {
        let (id, place) = self.live.get(block)?.origin?;
        let place = Place { block: self.index(id)?, ..place };
        self.part(place).filter(|p| place.choice < p.choices()).map(|_| place)
    }

    /// The first thing of every part that has some.
    fn places(&self) -> Vec<Place> {
        let blocks = self.transcript.blocks.iter().enumerate();
        blocks.flat_map(|(block, b)| b.parts.iter().enumerate().filter(|(_, p)| p.choices() > 0).map(move |(part, _)| Place { block, part, choice: 0 })).collect()
    }

    /// How far the device's own screen shows it, at so many letters a second.
    pub fn slowly(&mut self, columns: usize, speed: u32, now: u64) -> Option<Limit> {
        let own: Vec<Own> = self.live.iter().map(|l| Own { id: l.id, status: l.status, cleared: l.cleared }).collect();
        self.slow.go(&own, &self.transcript.blocks, self.transcript.version, columns, speed, now)
    }

    /// The same for the program that has the keys.
    pub fn program_slowly(&mut self, columns: usize, pace: Pace, now: u64) {
        let t = &self.transcript;
        let place = t.focus.and_then(|f| Some((self.live.get(f.block)?.id, t.blocks.get(f.block)?.parts.get(f.part)?)));
        match place {
            Some((id, part @ Part::Page(_))) => self.tube.go(id, part, t.version, columns, pace, now),
            Some((id, part @ Part::Cells(cells))) if cells.open => self.tube.go(id, part, t.version, columns, pace, now),
            // It is there again after the question.
            _ if self.is_question() => self.tube.hurry(),
            _ => self.tube.none(),
        }
    }

    /// Somebody has no time for that.
    pub fn hurry(&mut self) {
        self.tube.hurry();
        if let Some(last) = self.live.last().filter(|_| self.slow.is_behind()) {
            self.slow.hurry(last.id);
        }
    }

    /// The part above or below the one with the focus.
    fn neighbour(&self, up: bool) -> Option<Place> {
        let f = self.transcript.focus?;
        let mut all = self.places().into_iter();
        if up { all.rfind(|p| (p.block, p.part) < (f.block, f.part)) } else { all.find(|p| (p.block, p.part) > (f.block, f.part)) }
    }

    /// From the line up to the newest answer.
    pub fn enter(&mut self) {
        if let Some(p) = self.places().pop() {
            self.set_focus(Some(p));
        }
    }

    pub fn next_part(&mut self, up: bool) {
        let next = self.neighbour(up);
        if next.is_some() || !up {
            self.set_focus(next);
        }
    }

    fn width(&self, p: Place, columns: usize) -> usize {
        match self.part(p) {
            Some(Part::Items(items)) => grid_columns(items, columns),
            Some(Part::Buttons(names)) => names.len(),
            _ => 1,
        }
    }

    fn choices(&self, p: Place) -> usize {
        self.part(p).map_or(0, Part::choices)
    }

    pub fn up(&mut self, columns: usize) {
        let Some(f) = self.transcript.focus else { return };
        let width = self.width(f, columns).max(1);
        if f.choice >= width {
            return self.set_focus(Some(Place { choice: f.choice - width, ..f }));
        }
        if let Some(above) = self.neighbour(true) {
            let (n, width) = (self.choices(above), self.width(above, columns).max(1));
            // Into the last row, below or beside where one was.
            let choice = ((n - 1) / width * width + f.choice.min(width - 1)).min(n - 1);
            self.set_focus(Some(Place { choice, ..above }));
        }
    }

    /// Below the last answer is the line.
    pub fn down(&mut self, columns: usize) {
        let Some(f) = self.transcript.focus else { return };
        let (n, width) = (self.choices(f), self.width(f, columns).max(1));
        if f.choice / width < n.saturating_sub(1) / width {
            return self.set_focus(Some(Place { choice: (f.choice + width).min(n - 1), ..f }));
        }
        let below = self.neighbour(false).map(|p| Place { choice: (f.choice % width).min(self.width(p, columns) - 1).min(self.choices(p) - 1), ..p });
        self.set_focus(below);
        if below.is_none() {
            self.set_back(0);
        }
    }

    pub fn sideways(&mut self, right: bool) {
        let Some(f) = self.transcript.focus else { return };
        let choice = if right { (f.choice + 1).min(self.choices(f).saturating_sub(1)) } else { f.choice.saturating_sub(1) };
        self.set_focus(Some(Place { choice, ..f }));
    }

    pub fn far(&mut self, end: bool) {
        let Some(f) = self.transcript.focus else { return };
        let choice = if end { self.choices(f).saturating_sub(1) } else { 0 };
        self.set_focus(Some(Place { choice, ..f }));
    }

    /// Name and value to set, if it is a slider and moved.
    pub fn slide(&mut self, p: Place, to: i32) -> Option<(String, i32)> {
        let Some(&Part::Slider { value, min, max, .. }) = self.part(p) else { return None };
        let to = to.clamp(min, max.max(min));
        if to == value {
            return None;
        }
        if let Part::Slider { value, .. } = &mut self.change().blocks[p.block].parts[p.part] {
            *value = to;
        }
        match self.means(p) {
            Some(Means::Setting(name)) => Some((name.clone(), to)),
            _ => None,
        }
    }

    /// Sliders show what is true now: one block a turn.
    pub fn refresh(&mut self, world: &mut dyn World) {
        let blocks = self.transcript.blocks.len().max(1);
        self.refresh = (self.refresh + 1) % blocks;
        let Some(block) = self.transcript.blocks.get(self.refresh) else { return };
        for part in 0..block.parts.len() {
            let place = Place { block: self.refresh, part, choice: 0 };
            if let Some(Part::Slider { name, value, .. }) = self.part(place)
                && let Some(now) = world.setting(name).map(|s| s.value).filter(|v| v != value)
                && let Part::Slider { value, .. } = &mut self.change().blocks[place.block].parts[part]
            {
                *value = now;
            }
        }
    }

    /// What was started when a game of this name came last.
    fn path_of(&self, wanted: &str) -> Option<String> {
        let parts = self.live.iter().zip(&self.transcript.blocks).rev().flat_map(|(l, b)| l.means.iter().zip(&b.parts));
        parts.filter_map(|(m, p)| match (m, p) {
            (Means::Guest(Card { path: Some(path), .. }), Part::Guest { title, .. }) if title == wanted => Some(path.clone()),
            _ => None,
        }).next()
    }

    fn live_guest(&self) -> Option<Place> {
        let find = |l: &Live| l.means.iter().position(|m| matches!(m, Means::Guest(Card { live: true, .. })));
        self.live.iter().enumerate().rev().find_map(|(block, l)| find(l).map(|part| Place { block, part, choice: 0 }))
    }

    /// The guest that was there isn't the one in front any more. What was started, if it is known.
    fn behind(&mut self, open: bool) -> Option<String> {
        let p = self.live_guest()?;
        let shown = self.part(p)?.clone();
        let (Means::Guest(card), Part::Guest { title, .. }) = (&mut self.live[p.block].means[p.part], shown) else { return None };
        card.live = false;
        card.open = open.then_some(title);
        let path = card.path.clone();
        if let Part::Guest { lines, .. } = &mut self.change().blocks[p.block].parts[p.part] {
            lines.clear();
        }
        self.stands(p.block, p.part);
        path
    }

    /// Says in its line what became of a guest.
    fn stands(&mut self, block: usize, part: usize) {
        let Means::Guest(card) = &self.live[block].means[part] else { return };
        let now = match card {
            Card { live: true, .. } => Stands::Here,
            Card { open: Some(_), .. } => Stands::Open,
            Card { path: Some(_), .. } => Stands::Ended,
            _ => Stands::Gone,
        };
        if let Part::Guest { stands, .. } = &self.transcript.blocks[block].parts[part]
            && *stands != now
            && let Part::Guest { stands, .. } = &mut self.change().blocks[block].parts[part]
        {
            *stands = now;
        }
    }

    /// Somebody else took the place of the guest that was there: it is still open.
    pub fn guest_left(&mut self) {
        self.behind(true);
    }

    /// `crash`: why, if it wasn't ended by anybody.
    pub fn guest_ended(&mut self, crash: Option<String>) {
        let place = self.live_guest();
        self.behind(false);
        let Some(why) = crash else { return };
        match place.and_then(|p| self.change().blocks[p.block].parts.get_mut(p.part)) {
            Some(Part::Guest { lines, .. }) => {
                *lines = vec![text::line(Ink::Bright, format!("crashed: {why}"))];
            }
            _ => self.say(text::line(Ink::Bright, format!("The game crashed: {why}"))),
        }
    }

    /// What the lines of guests stand for is true again: some were left with a key, others ended behind the one in front.
    pub fn opened(&mut self, all: &[Open]) {
        for block in 0..self.live.len() {
            for part in 0..self.live[block].means.len() {
                let Means::Guest(card) = &mut self.live[block].means[part] else { continue };
                let Some(id) = card.id.filter(|_| !card.live) else { continue };
                card.open = all.iter().find(|o| o.id == id).map(|o| crate::path::name(&o.folder).into());
                self.stands(block, part);
            }
        }
    }

    /// The line of a command.
    pub fn typed(&self, id: u32) -> Option<&str> {
        self.transcript.blocks[self.index(id)?].typed.as_deref()
    }

    /// Of a program that somebody leaves only a line stays, which leads back to it.
    pub fn lay_aside(&mut self, id: u32, number: u32, title: &str) -> Laid {
        let Some(i) = self.index(id) else { return Laid { block: Block::default(), means: Vec::new(), status: false, cleared: false, bytes: 0, focus: None } };
        let focus = self.transcript.focus.filter(|f| f.block == i).map(|f| (f.part, f.choice));
        let block = &mut self.change().blocks[i];
        let line = Block { folder: block.folder.clone(), typed: block.typed.clone(), ..Block::default() };
        let block = core::mem::replace(block, line);
        let live = &mut self.live[i];
        let laid = Laid { block, means: core::mem::take(&mut live.means), status: live.status, cleared: live.cleared, bytes: live.bytes, focus };
        (live.status, live.cleared, live.bytes) = (false, false, title.len());
        self.set_focus(None);
        self.set_back(0);
        self.shifted = true;
        self.add(id, Part::Guest { title: title.into(), stands: Stands::Open, lines: vec![] }, Means::Program(number));
        self.slow.hurry(id);
        laid
    }

    fn line_of(&self, number: u32) -> Option<Place> {
        let find = |l: &Live| l.means.iter().position(|m| matches!(m, Means::Program(n) if *n == number));
        self.live.iter().enumerate().rev().find_map(|(block, l)| find(l).map(|part| Place { block, part, choice: 0 }))
    }

    /// It is in front again, below everything that was said meanwhile. Returns the number of its block.
    pub fn take_up(&mut self, laid: Laid, number: u32) -> u32 {
        let origin = self.line_of(number).and_then(|p| {
            self.change().blocks.remove(p.block);
            self.live.remove(p.block).origin
        });
        self.shifted = true;
        let id = self.push(laid.block, origin);
        let block = self.live.len() - 1;
        let live = &mut self.live[block];
        (live.means, live.status, live.cleared, live.bytes) = (laid.means, laid.status, laid.cleared, laid.bytes);
        self.set_focus(laid.focus.map(|(part, choice)| Place { block, part, choice }));
        self.set_back(0);
        self.slow.hurry(id);
        self.tube.known(id);
        id
    }

    /// `why`: if nobody wanted that.
    pub fn program_ended(&mut self, number: u32, why: Option<Line>) {
        let Some(p) = self.line_of(number) else {
            return why.into_iter().for_each(|why| self.say(why));
        };
        self.live[p.block].means[p.part] = Means::Nothing;
        if let Part::Guest { stands, lines, .. } = &mut self.change().blocks[p.block].parts[p.part] {
            (*stands, *lines) = (Stands::Gone, why.into_iter().collect());
        }
    }

    /// The line of a guest that is open, if nobody has written anything below it since: what the shell says by itself doesn't count, nor do its own
    /// programs, which come down to the end whenever they are in front.
    fn unwritten(&self, guest: u32) -> Option<Place> {
        let is_it = |m: &Means| matches!(m, Means::Guest(Card { id: Some(id), live, open, .. }) if *id == guest && (*live || open.is_some()));
        for (block, live) in self.live.iter().enumerate().rev() {
            let said = &self.transcript.blocks[block];
            if let Some(part) = live.means.iter().rposition(is_it).filter(|_| !said.busy) {
                return Some(Place { block, part, choice: 0 });
            }
            let is_front = |p: &Part| matches!(p, Part::Page(_)) || matches!(p, Part::Cells(c) if c.open);
            let is_program = said.busy || said.parts.iter().any(is_front) || live.means.iter().any(|m| matches!(m, Means::Program(_)));
            if said.typed.is_some() && !is_program {
                return None;
            }
        }
        None
    }

    /// This block comes down to the end. `other`: a line that this one takes the place of.
    fn lower(&mut self, block: usize, other: Option<usize>) {
        if block + 1 == self.live.len() {
            return;
        }
        let focus = self.transcript.focus.and_then(|f| Some((self.id(f.block)?, f)));
        let t = self.change();
        t.marked = None;
        let lowered = t.blocks.remove(block);
        t.blocks.push(lowered);
        let live = self.live.remove(block);
        self.live.push(live);
        if let Some(other) = other {
            // It was behind that one.
            self.live.remove(other - 1);
            self.change().blocks.remove(other - 1);
        }
        self.set_focus(focus.and_then(|(id, f)| Some(Place { block: self.index(id)?, ..f })));
        self.shifted = true;
    }

    /// The guest that is there now, in the last block: one that was frozen is where the shell goes on.
    pub fn guest(&mut self, guest: &Guest) -> Option<Place> {
        let last = self.transcript.blocks.len().wrapping_sub(1);
        let mut place = self.live_guest();
        let is_same = |p: &Place| matches!(self.means(*p), Some(Means::Guest(card)) if card.id == Some(guest.id));
        let same = place.as_ref().is_some_and(is_same);
        let own = place.filter(|p| !same && p.block == last && self.transcript.blocks[last].typed.is_none());
        let comes = !same || guest.frozen && place.is_some_and(|p| p.block != last);
        if let Some(old) = self.unwritten(guest.id).filter(|_| comes) {
            // Its line comes along: going round and round would else leave one each time.
            self.behind(true);
            let alone = own.filter(|p| self.transcript.blocks[p.block].parts.len() == 1);
            self.lower(old.block, alone.map(|p| p.block));
            let block = self.live.len() - 1;
            if let Means::Guest(card) = &mut self.live[block].means[old.part] {
                (card.live, card.open) = (true, None);
            }
            self.stands(block, old.part);
            place = Some(Place { block, ..old });
        } else if let Some(p) = own {
            // From one to the next with a key: that isn't worth a block for each.
            let known = self.path_of(&guest.title);
            if let Means::Guest(card) = &mut self.live[p.block].means[p.part] {
                (card.id, card.path) = (Some(guest.id), known);
            }
            if let Part::Guest { title, .. } = &mut self.change().blocks[p.block].parts[p.part] {
                *title = guest.title.clone();
            }
        } else if comes {
            let path = self.behind(true).filter(|_| same).or_else(|| self.path_of(&guest.title));
            let id = self.push(Block::default(), None);
            self.add(id, Part::Guest { title: guest.title.clone(), stands: Stands::Here, lines: vec![] }, Means::Guest(Card { id: Some(guest.id), path, live: true, open: None }));
            place = self.live_guest();
        }
        let p = place?;
        if let Part::Guest { lines, .. } = &mut self.change().blocks[p.block].parts[p.part] {
            lines.clear();
        }
        Some(p)
    }

    fn drop_first(&mut self, block: usize) {
        let id = self.live[block].id;
        let part = self.change().blocks[block].parts.remove(0);
        self.live[block].means.remove(0);
        self.live[block].bytes = self.live[block].bytes.saturating_sub(weight(&part));
        let moved = |p: Place| Some(Place { part: p.part.checked_sub(1)?, ..p });
        for l in &mut self.live {
            l.origin = l.origin.and_then(|(of, p)| if of == id { Some((of, moved(p)?)) } else { Some((of, p)) });
        }
        self.shifted = true;
        self.unmark(block);
        if let Some(f) = self.transcript.focus.filter(|f| f.block == block) {
            self.set_focus(moved(f));
        }
    }

    /// Old blocks go away, but never the one that is at work.
    pub fn bound(&mut self, busy: Option<u32>) {
        self.gone.pop();
        if self.bounded == self.transcript.version {
            return;
        }
        // One that goes on and on loses its beginning.
        for i in 0..self.live.len() {
            while self.live[i].bytes > MOST_TEXT && self.live[i].means.len() > 4 || self.live[i].means.len() > MOST_PARTS {
                self.drop_first(i);
            }
        }
        let cost = |b: &Block| -> usize {
            let part = |p: &Part| match p {
                Part::Text(lines) => lines.len(),
                Part::Items(items) => items.len(),
                Part::Page(page) => page.rows.len(),
                Part::Cells(cells) => cells.rows,
                _ => 1,
            };
            1 + b.parts.iter().map(part).sum::<usize>()
        };
        let mut all: usize = self.transcript.blocks.iter().map(cost).sum();
        let mut bytes: usize = self.live.iter().map(|l| l.bytes).sum();
        while self.live.len() > 1 && (self.live.len() > MOST_BLOCKS || all > MOST || bytes > MOST_BYTES) && Some(self.live[0].id) != busy {
            all -= cost(&self.transcript.blocks[0]);
            bytes -= self.live.remove(0).bytes;
            let t = self.change();
            let block = t.blocks.remove(0);
            let moved = |p: Place| Some(Place { block: p.block.checked_sub(1)?, ..p });
            t.focus = t.focus.and_then(moved);
            let moved = |p: Point| Some(Point { block: if p.block == Point::TYPING { p.block } else { p.block.checked_sub(1)? }, ..p });
            t.marked = t.marked.and_then(|(from, to)| Some((moved(from)?, moved(to)?)));
            self.gone.push(block);
        }
        self.bounded = self.transcript.version;
    }
}
