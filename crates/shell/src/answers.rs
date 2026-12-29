//! The transcript, and what the things in it stand for.

use crate::{
    path, text,
    work::{Out, Target},
};
use alloc::{format, string::String, sync::Arc, vec, vec::Vec};
use luneo_beam_home::{Block, Cells, Guest, Ink, Item, Line, Page, Part, Picture, Place, Transcript, World, grid_columns};

#[derive(Clone, Debug)]
pub enum Means {
    Nothing,
    /// One for each choice.
    Targets(Vec<Target>),
    Setting(String),
    /// Buttons that a command waits for.
    Answer,
    /// A text that was edited: its path, and whether with the keys of vi.
    Page(String, bool),
    /// A line for each that is open; `None` is the shell itself.
    Overview(Vec<Option<String>>),
    /// `live`: the guest that is there now, otherwise a picture of it. `path`: what was started.
    Guest { path: Option<String>, live: bool },
}

/// What belongs to a block and isn't drawn.
struct Live {
    id: u32,
    means: Vec<Means>,
    /// The thing whose choice led here.
    origin: Option<(u32, Place)>,
    /// The last part says how far the command is.
    status: bool,
}

const MOST_BLOCKS: usize = 100;
/// Lines and things of all blocks together.
const MOST: usize = 6000;
/// A picture counts as so many of them.
const PICTURE: usize = 200;
/// Lines of one text.
const MOST_LINES: usize = 2000;

#[derive(Default)]
pub struct Answers {
    pub transcript: Transcript,
    live: Vec<Live>,
    next_id: u32,
    /// The block whose sliders are looked at next.
    refresh: usize,
    /// Blocks that went away: to free a big one takes time, so it is one a turn.
    gone: Vec<Block>,
    /// The version that `bound` saw last.
    bounded: u32,
}

impl Answers {
    fn change(&mut self) -> &mut Transcript {
        self.transcript.version = self.transcript.version.wrapping_add(1);
        &mut self.transcript
    }

    pub fn line(&mut self, folder: String, typing: String, cursor: usize, hint: String) {
        let t = &self.transcript;
        if (&t.folder, &t.typing, t.cursor, &t.hint) != (&folder, &typing, cursor, &hint) {
            let t = self.change();
            (t.folder, t.typing, t.cursor, t.hint) = (folder, typing, cursor, hint);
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
            Part::Items { items, large } => items.len().div_ceil(grid_columns(items, *large, columns)) * if *large { 8 } else { 1 },
            Part::Slider { .. } | Part::Buttons(_) => 2,
            Part::Guest { .. } => 16,
            Part::Page(page) => page.rows.len() + page.status.len() + 2,
            Part::Cells(cells) => cells.rows + 1,
        };
        self.transcript.blocks.iter().map(|b| 2 + b.parts.iter().map(part).sum::<usize>()).sum()
    }

    pub fn scroll(&mut self, lines: isize, columns: usize) {
        let back = self.transcript.back.saturating_add_signed(lines);
        self.set_back(if lines > 0 { back.min(self.height(columns)) } else { back });
    }

    fn push(&mut self, block: Block, origin: Option<(u32, Place)>) -> u32 {
        self.next_id += 1;
        let means = vec![Means::Nothing; block.parts.len()];
        self.live.push(Live { id: self.next_id, means, origin, status: false });
        self.change().blocks.push(block);
        self.next_id
    }

    /// A block for a line that begins to work.
    pub fn begin(&mut self, folder: &str, line: &str, origin: Option<(u32, Place)>) -> u32 {
        self.push(Block { folder: folder.into(), typed: Some(line.into()), parts: vec![], busy: true }, origin)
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

    fn index(&self, id: u32) -> Option<usize> {
        self.live.iter().position(|l| l.id == id)
    }

    fn add(&mut self, id: u32, part: Part, means: Means) {
        let Some(i) = self.index(id) else { return };
        self.drop_status(i);
        self.live[i].means.push(means);
        self.change().blocks[i].parts.push(part);
    }

    fn drop_status(&mut self, i: usize) {
        if core::mem::take(&mut self.live[i].status) {
            self.live[i].means.pop();
            self.change().blocks[i].parts.pop();
        }
    }

    fn add_buttons(&mut self, id: u32, lines: Vec<(String, String)>) {
        let (names, lines): (Vec<String>, Vec<Target>) = lines.into_iter().map(|(n, l)| (n, Target::Line(l))).unzip();
        self.add(id, Part::Buttons(names), Means::Targets(lines));
    }

    pub fn add_line(&mut self, id: u32, line: Line) {
        self.add_lines(id, vec![line]);
    }

    fn add_lines(&mut self, id: u32, new: Vec<Line>) {
        let Some(i) = self.index(id) else { return };
        self.drop_status(i);
        if let Some(Part::Text(lines)) = self.change().blocks[i].parts.last_mut() {
            lines.extend(new);
            lines.drain(..lines.len().saturating_sub(MOST_LINES));
            return;
        }
        self.add(id, Part::Text(new), Means::Nothing);
    }

    pub fn publish(&mut self, id: u32, out: Out, world: &mut dyn World) {
        match out {
            Out::Lines(lines) => self.add_lines(id, lines),
            Out::More(mut line) => {
                let last = self.index(id).and_then(|i| self.change().blocks[i].parts.last_mut());
                match last {
                    Some(Part::Text(lines)) if !lines.is_empty() => lines.last_mut().unwrap_or(&mut Vec::new()).append(&mut line),
                    _ => self.add_lines(id, vec![line]),
                }
            }
            Out::Items { items, large, targets } => self.add(id, Part::Items { items, large }, Means::Targets(targets)),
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
            Out::Clear => self.clear(None),
            Out::Started { title, path, old } => {
                self.still(old, STAYS);
                let path = path.or_else(|| self.path_of(&title));
                self.add(id, Part::Guest { title, still: None, lines: guest_lines(false) }, Means::Guest { path, live: true });
            }
            Out::Cells(cells) => self.cells(id, cells),
            // The shell's own.
            Out::Folder(_) => (),
        }
    }

    /// What is in sight of the text that the command of a block has open. It takes the place of a question that was answered.
    pub fn page(&mut self, id: u32, page: Page, path: &str, vi: bool) {
        let Some(block) = self.index(id) else { return };
        let is_open = |p: &Part| matches!(p, Part::Page(Page { open: true, .. }));
        let part = match self.transcript.blocks[block].parts.iter().rposition(is_open) {
            Some(part) => part,
            None => {
                self.add(id, Part::Page(Page::default()), Means::Page(path.into(), vi));
                self.transcript.blocks[block].parts.len() - 1
            }
        };
        let (open, asked) = (page.open, self.is_question());
        // It may have another name by now.
        self.live[block].means[part] = Means::Page(path.into(), vi);
        let b = &mut self.change().blocks[block];
        // The page says itself how it goes on.
        b.busy = false;
        b.parts[part] = Part::Page(page);
        if !asked {
            b.parts.truncate(part + 1);
            self.live[block].means.truncate(part + 1);
            self.set_focus(open.then_some(Place { block, part, choice: 0 }));
            self.set_back(0);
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
        let parts = &mut self.change().blocks[block].parts;
        parts[part] = Part::Cells(cells);
        if open {
            parts.truncate(part + 1);
            self.live[block].means.truncate(part + 1);
            self.set_back(0);
        }
        self.set_focus(open.then_some(Place { block, part, choice: 0 }));
    }

    /// The command of a block ended.
    pub fn finish(&mut self, id: u32, lead: bool, idle: bool) {
        let Some(i) = self.index(id) else { return };
        self.drop_status(i);
        self.drop_question();
        self.change().blocks[i].busy = false;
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
        let place = self.question();
        self.set_focus(place);
        self.set_back(0);
    }

    fn drop_question(&mut self) {
        if let Some(p) = self.question() {
            self.replace(p, vec![], Means::Nothing);
        }
    }

    fn replace(&mut self, p: Place, lines: Vec<Line>, means: Means) {
        self.live[p.block].means[p.part] = means;
        self.change().blocks[p.block].parts[p.part] = Part::Text(lines);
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

    /// False: there is nothing to choose.
    pub fn choose(&mut self, p: Place) -> bool {
        let there = self.part(p).is_some_and(|part| p.choice < part.choices());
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
            Some(Part::Items { items, large }) => grid_columns(items, *large, columns),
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
            (Means::Guest { path: Some(path), .. }, Part::Guest { title, .. }) if title == wanted => Some(path.clone()),
            _ => None,
        }).next()
    }

    /// All open games and the shell side by side, the one at `at` chosen.
    pub fn overview(&mut self, items: Vec<Item>, means: Vec<Option<String>>, at: usize) {
        self.drop_overview();
        let id = self.push(Block::default(), None);
        self.add(id, Part::Items { items, large: true }, Means::Overview(means));
        let block = self.transcript.blocks.len() - 1;
        self.set_focus(Some(Place { block, part: 0, choice: at }));
        self.set_back(0);
    }

    /// Whether the overview is there and has the focus.
    pub fn in_overview(&self) -> bool {
        self.transcript.focus.is_some_and(|p| matches!(self.means(p), Some(Means::Overview(_))))
    }

    pub fn drop_overview(&mut self) {
        let Some(i) = self.live.iter().position(|l| l.means.iter().any(|m| matches!(m, Means::Overview(_)))) else { return };
        self.live.remove(i);
        let block = self.change().blocks.remove(i);
        self.gone.push(block);
        let focus = self.transcript.focus.filter(|f| f.block != i).map(|f| Place { block: f.block - (f.block > i) as usize, ..f });
        self.set_focus(focus);
    }

    fn live_guest(&self) -> Option<Place> {
        let find = |l: &Live| l.means.iter().position(|m| matches!(m, Means::Guest { live: true, .. }));
        self.live.iter().enumerate().rev().find_map(|(block, l)| find(l).map(|part| Place { block, part, choice: 0 }))
    }

    /// The guest that was there is only a picture from now on. What was started, if it is known.
    fn still(&mut self, picture: Option<Arc<Picture>>, hint: &str) -> Option<String> {
        let p = self.live_guest()?;
        let Means::Guest { path, live } = &mut self.live[p.block].means[p.part] else { return None };
        *live = false;
        let path = path.clone();
        if let Part::Guest { still, lines, .. } = &mut self.change().blocks[p.block].parts[p.part] {
            *still = picture;
            *lines = if path.is_some() { vec![text::line(Ink::Dim, hint)] } else { vec![] };
        }
        path
    }

    /// `crash`: why, if it wasn't ended by anybody.
    pub fn guest_ended(&mut self, picture: Option<Arc<Picture>>, crash: Option<String>) {
        let place = self.live_guest();
        self.still(picture, if crash.is_some() { "Enter starts it again" } else { "ended. Enter starts it again" });
        let Some(why) = crash else { return };
        match place.and_then(|p| self.change().blocks[p.block].parts.get_mut(p.part)) {
            Some(Part::Guest { lines, .. }) => lines.insert(0, text::line(Ink::Bright, format!("crashed: {why}"))),
            _ => self.say(text::line(Ink::Bright, format!("The game crashed: {why}"))),
        }
    }

    /// The guest that is there now, in the last block: one that was frozen is where the shell goes on.
    pub fn guest(&mut self, guest: &Guest, picture: impl FnOnce() -> Option<Arc<Picture>>) -> Option<Place> {
        let last = self.transcript.blocks.len().wrapping_sub(1);
        let mut place = self.live_guest();
        let is_same = |p: &Place| matches!(self.part(*p), Some(Part::Guest { title, .. }) if *title == guest.title);
        let same = place.as_ref().is_some_and(is_same);
        if !same || guest.frozen && place.is_some_and(|p| p.block != last) {
            let path = self.still(if same { picture() } else { None }, STAYS).filter(|_| same).or_else(|| self.path_of(&guest.title));
            let id = self.push(Block::default(), None);
            self.add(id, Part::Guest { title: guest.title.clone(), still: None, lines: vec![] }, Means::Guest { path, live: true });
            place = self.live_guest();
        }
        let p = place?;
        if let Part::Guest { lines, .. } = &mut self.change().blocks[p.block].parts[p.part] {
            *lines = guest_lines(guest.frozen);
        }
        Some(p)
    }

    /// Old blocks go away, but never the one that is at work.
    pub fn bound(&mut self, busy: Option<u32>) {
        self.gone.pop();
        if self.bounded == self.transcript.version {
            return;
        }
        let cost = |b: &Block| -> usize {
            let part = |p: &Part| match p {
                Part::Text(lines) => lines.len(),
                Part::Items { items, .. } => items.iter().map(|i| if i.picture.is_some() { PICTURE } else { 1 }).sum(),
                Part::Guest { still: Some(_), .. } => PICTURE,
                Part::Page(page) => page.rows.len(),
                Part::Cells(cells) => cells.rows,
                _ => 1,
            };
            1 + b.parts.iter().map(part).sum::<usize>()
        };
        let mut all: usize = self.transcript.blocks.iter().map(cost).sum();
        while self.live.len() > 1 && (self.live.len() > MOST_BLOCKS || all > MOST) && Some(self.live[0].id) != busy {
            all -= cost(&self.transcript.blocks[0]);
            self.live.remove(0);
            let t = self.change();
            let block = t.blocks.remove(0);
            t.focus = t.focus.and_then(|f| Some(Place { block: f.block.checked_sub(1)?, ..f }));
            self.gone.push(block);
        }
        self.bounded = self.transcript.version;
    }
}

/// Below the picture of a game that another one took the place of.
const STAYS: &str = "stays open. Enter goes on";

fn guest_lines(frozen: bool) -> Vec<Line> {
    if frozen { vec![text::line(Ink::Normal, "frozen"), text::line(Ink::Dim, format!("{:6}goes on", "Enter"))] } else { vec![text::line(Ink::Normal, "running")] }
}
