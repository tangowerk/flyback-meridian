//! The transcript, and what the things in it stand for.

use crate::{
    actions::Act,
    path,
    streams::LONGEST,
    text,
    work::{Out, Target},
};
use alloc::{format, string::String, sync::Arc, vec, vec::Vec};
use luneo_beam_home::{ACTIONS, Actions, Block, Cells, Guest, Ink, Item, Line, Open, Page, Part, Picture, Place, Transcript, World, grid_columns};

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
    Guest(Card),
}

/// What is known of a guest that is shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    /// The number it has while it is open.
    pub id: Option<u32>,
    /// What was started.
    pub path: Option<String>,
    /// It is the one that is there now, otherwise only a picture of it.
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

/// Every so many pixels one of them.
fn smaller(p: &Picture) -> Picture {
    let by = p.width.div_ceil(SMALL).max(1);
    let (width, height) = (p.width / by, p.height / by);
    let pixels = (0..width * height).filter_map(|i| p.pixels.get((i / width * p.width + i % width) * by).copied()).collect();
    Picture { width, height, pixels }
}

/// Bytes that a part needs, by and large.
fn weight(part: &Part) -> usize {
    100 + match part {
        Part::Text(lines) => lines.iter().map(text::bytes).sum(),
        // What each stands for has its path.
        Part::Items { items, .. } => items.iter().map(|i| 2 * i.name.len() + i.note.len() + size_of::<Item>() + size_of::<Target>() + i.picture.as_ref().map_or(0, |p| p.pixels.len() * 4)).sum(),
        _ => 0,
    }
}

const MOST_BLOCKS: usize = 100;
/// Lines and things of all blocks together.
const MOST: usize = 6000;
/// A picture counts as so many of them.
const PICTURE: usize = 200;
/// Lines of one text.
const MOST_LINES: usize = 2000;
/// Bytes of one block, and of all.
const MOST_TEXT: usize = 512 << 10;
const MOST_BYTES: usize = 4 << 20;
/// Bytes of the last pictures of games: the ones before are kept as small ones.
const MOST_STILLS: usize = 6 << 20;
const SMALL: usize = 96;
/// Parts of one block.
const MOST_PARTS: usize = 200;

#[derive(Default)]
pub struct Answers {
    pub transcript: Transcript,
    /// What the buttons of `Transcript::actions` do.
    acts: Vec<Act>,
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
        if self.transcript.actions.is_some() && focus.is_none_or(|f| f.part != ACTIONS) {
            self.change().actions = None;
            self.acts.clear();
        }
    }

    /// A row of buttons below a thing, the first of them with the focus.
    pub fn set_actions<'a>(&mut self, of: Place, row: impl IntoIterator<Item = (&'a str, Act)>) {
        let (names, acts): (Vec<String>, Vec<Act>) = row.into_iter().map(|(name, act)| (name.into(), act)).unzip();
        if !names.is_empty() {
            self.change().actions = Some(Actions { of, names });
            self.acts = acts;
            self.set_focus(Some(Place { block: of.block, part: ACTIONS, choice: 0 }));
        }
    }

    /// The thing that has such a row now.
    pub fn acting(&self) -> Option<Place> {
        self.transcript.actions.as_ref().map(|a| a.of)
    }

    pub fn act(&self, choice: usize) -> Option<Act> {
        self.acts.get(choice).cloned()
    }

    /// The row goes, and the focus back to its thing.
    pub fn close_actions(&mut self) {
        if let Some(of) = self.acting() {
            self.set_focus(Some(of));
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
            Part::Guest { .. } => 10,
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
        let bytes = block.typed.as_ref().map_or(0, String::len);
        self.live.push(Live { id: self.next_id, means, origin, status: false, cleared: false, bytes });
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
        self.live[i].bytes += weight(&part);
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
        }
        self.live[i].bytes = bytes;
    }

    pub fn publish(&mut self, id: u32, out: Out, world: &mut dyn World) {
        match out {
            Out::Lines(lines) => self.add_lines(id, lines),
            Out::More(line) => self.add_words(id, line, true),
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
            Out::Started { id: guest, title, path, old } => {
                self.still(old, true);
                let path = path.or_else(|| self.path_of(&title));
                self.add(id, Part::Guest { title, still: None, lines: guest_lines(false) }, Means::Guest(Card { id: guest, path, live: true, open: None }));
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
        if self.live[i].cleared && self.transcript.blocks[i].parts.is_empty() {
            self.live.remove(i);
            self.change().blocks.remove(i);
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

    pub fn is_there(&self, p: Place) -> bool {
        p.choice < self.choices(p) && (p.part != ACTIONS || self.acting().is_some_and(|of| of.block == p.block))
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
        if p.part == ACTIONS {
            return self.acts.len();
        }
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

    /// The guest that was there is only a picture from now on. What was started, if it is known.
    fn still(&mut self, picture: Option<Arc<Picture>>, open: bool) -> Option<String> {
        let p = self.live_guest()?;
        let shown = self.part(p)?.clone();
        let (Means::Guest(card), Part::Guest { title, .. }) = (&mut self.live[p.block].means[p.part], shown) else { return None };
        card.live = false;
        card.open = open.then_some(title);
        let card = card.clone();
        if let Part::Guest { still, lines, .. } = &mut self.change().blocks[p.block].parts[p.part] {
            *still = picture;
            *lines = still_lines(&card);
        }
        card.path
    }

    /// Somebody else took the place of the guest that was there: it is still open.
    pub fn guest_left(&mut self) {
        self.still(None, true);
    }

    /// `crash`: why, if it wasn't ended by anybody.
    pub fn guest_ended(&mut self, picture: Option<Arc<Picture>>, crash: Option<String>) {
        let place = self.live_guest();
        self.still(picture, false);
        let Some(why) = crash else { return };
        match place.and_then(|p| self.change().blocks[p.block].parts.get_mut(p.part)) {
            Some(Part::Guest { lines, .. }) => {
                *lines = if lines.is_empty() { vec![] } else { vec![text::line(Ink::Dim, "Enter starts it again")] };
                lines.insert(0, text::line(Ink::Bright, format!("crashed: {why}")));
            }
            _ => self.say(text::line(Ink::Bright, format!("The game crashed: {why}"))),
        }
    }

    /// What the pictures of guests say is true again: some were left with a key, others ended behind the one in front.
    pub fn opened(&mut self, all: &[Open]) {
        for block in 0..self.live.len() {
            for part in 0..self.live[block].means.len() {
                let Means::Guest(card) = &mut self.live[block].means[part] else { continue };
                let Some(id) = card.id.filter(|_| !card.live) else { continue };
                let there = all.iter().find(|o| o.id == id);
                let open = there.map(|o| crate::path::name(&o.folder).into());
                let other = card.open.is_some() != open.is_some();
                card.open = open;
                if !other && there.is_none() {
                    continue;
                }
                let lines = still_lines(card);
                let Part::Guest { still, .. } = &self.transcript.blocks[block].parts[part] else { continue };
                // The one in front has a new one all the time.
                let picture = there.filter(|o| !o.front || still.is_none()).and_then(|o| o.picture.clone());
                let picture = picture.filter(|p| still.as_ref().is_none_or(|s| !Arc::ptr_eq(s, p)));
                if !other && picture.is_none() {
                    continue;
                }
                if let Part::Guest { still, lines: old, .. } = &mut self.change().blocks[block].parts[part] {
                    *old = lines;
                    *still = picture.or(still.take());
                }
            }
        }
    }

    /// The guest that is there now, in the last block: one that was frozen is where the shell goes on.
    pub fn guest(&mut self, guest: &Guest, picture: impl FnOnce() -> Option<Arc<Picture>>) -> Option<Place> {
        let last = self.transcript.blocks.len().wrapping_sub(1);
        let mut place = self.live_guest();
        let is_same = |p: &Place| matches!(self.means(*p), Some(Means::Guest(card)) if card.id == Some(guest.id));
        let same = place.as_ref().is_some_and(is_same);
        let own = place.filter(|p| p.block == last && self.transcript.blocks[last].typed.is_none());
        if let Some(p) = own.filter(|_| !same) {
            // From one to the next with a key: that isn't worth a block for each.
            let known = self.path_of(&guest.title);
            if let Means::Guest(card) = &mut self.live[p.block].means[p.part] {
                (card.id, card.path) = (Some(guest.id), known);
            }
            if let Part::Guest { title, .. } = &mut self.change().blocks[p.block].parts[p.part] {
                *title = guest.title.clone();
            }
        } else if !same || guest.frozen && place.is_some_and(|p| p.block != last) {
            let path = self.still(if same { picture() } else { None }, true).filter(|_| same).or_else(|| self.path_of(&guest.title));
            let id = self.push(Block::default(), None);
            self.add(id, Part::Guest { title: guest.title.clone(), still: None, lines: vec![] }, Means::Guest(Card { id: Some(guest.id), path, live: true, open: None }));
            place = self.live_guest();
        }
        let p = place?;
        if let Part::Guest { lines, .. } = &mut self.change().blocks[p.block].parts[p.part] {
            *lines = guest_lines(guest.frozen);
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
        if let Some(actions) = &mut self.transcript.actions {
            if actions.of.block == block {
                match moved(actions.of) {
                    Some(of) => actions.of = of,
                    None => self.set_focus(None),
                }
            }
        } else if let Some(f) = self.transcript.focus.filter(|f| f.block == block) {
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
        let mut stills = 0;
        for part in self.transcript.blocks.iter_mut().rev().flat_map(|b| b.parts.iter_mut().rev()) {
            // Whoever else has it needs it anyway: it is open, or in sight.
            if let Part::Guest { still: Some(still), .. } = part
                && Arc::strong_count(still) == 1
            {
                stills += still.pixels.len() * 4;
                if stills > MOST_STILLS && still.width > SMALL {
                    *still = Arc::new(smaller(still));
                }
            }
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
        let mut bytes: usize = self.live.iter().map(|l| l.bytes).sum();
        while self.live.len() > 1 && (self.live.len() > MOST_BLOCKS || all > MOST || bytes > MOST_BYTES) && Some(self.live[0].id) != busy {
            all -= cost(&self.transcript.blocks[0]);
            bytes -= self.live.remove(0).bytes;
            let t = self.change();
            let block = t.blocks.remove(0);
            let moved = |p: Place| Some(Place { block: p.block.checked_sub(1)?, ..p });
            t.focus = t.focus.and_then(moved);
            t.actions = t.actions.take().and_then(|a| Some(Actions { of: moved(a.of)?, ..a }));
            self.gone.push(block);
        }
        self.bounded = self.transcript.version;
    }
}

/// Below the picture of a guest that isn't in front.
fn still_lines(card: &Card) -> Vec<Line> {
    match (&card.open, &card.path) {
        (Some(_), _) => vec![text::line(Ink::Dim, "is open. Enter goes there")],
        (None, Some(_)) => vec![text::line(Ink::Dim, "ended. Enter starts it again")],
        (None, None) => vec![],
    }
}

fn guest_lines(frozen: bool) -> Vec<Line> {
    if frozen { vec![text::line(Ink::Normal, "frozen"), text::line(Ink::Dim, format!("{:6}goes on", "Enter"))] } else { vec![text::line(Ink::Normal, "running")] }
}
