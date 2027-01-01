//! The answers as a terminal of the 70s writes them: letter by letter, as many a second as the line has room for. Nothing here holds up a command: the
//! transcript has all of it at once, and only the device's own screen gets to know how far it is.

use flyback_home::{Block, Item, Limit, Line, Part, Tick, grid_columns};

/// Letters that tick one after the other, in microseconds: more would be one tone.
pub const TICK_US: u64 = 25_000;
/// So much is made up for after a turn that took long.
pub const LATE_US: u64 = 100_000;

/// What is known of a block besides what is drawn.
#[derive(Clone, Copy)]
pub struct Own {
    pub id: u32,
    /// Its last part says how far the command is: that is another one all the time.
    pub status: bool,
    /// It empties the screen again and again.
    pub cleared: bool,
}

/// Up to where it has come: everything before is on the screen.
#[derive(Default)]
pub struct Slow {
    /// Of the block.
    id: u32,
    part: usize,
    /// Of a text, or an item.
    line: usize,
    letters: usize,
    /// When the next letter comes.
    due: u64,
    /// Up to this block somebody was in a hurry.
    hurry: u32,
    is_behind: bool,
    /// The version of the transcript that was all there.
    done: Option<u32>,
    ticked: u64,
    tick: Option<Tick>,
}

/// What the next step is.
enum Step {
    /// This letter comes, and takes as long as so many quarters of one.
    Letter(char, u64),
    /// The next line.
    Line,
    /// Nothing that takes time.
    On,
    /// There is no more.
    End,
}

fn letter(line: &Line, n: usize) -> Option<char> {
    line.iter().flat_map(|span| span.text.chars()).nth(n)
}

fn length(line: &Line) -> usize {
    line.iter().map(|span| span.text.chars().count()).sum()
}

fn item_letter(item: &Item, n: usize) -> Option<char> {
    let space = (!item.note.is_empty()).then_some(' ');
    item.name.chars().chain(space).chain(item.note.chars()).nth(n)
}

impl Slow {
    /// Whether there is more than the screen shows.
    pub fn is_behind(&self) -> bool {
        self.is_behind
    }

    /// All up to the end of this block is to be seen at once, however much is still to come there.
    pub fn hurry(&mut self, id: u32) {
        self.hurry = self.hurry.max(id);
    }

    /// Lines at the beginning of a text went away.
    pub fn drained(&mut self, id: u32, part: usize, lines: usize) {
        if (self.id, self.part) == (id, part) {
            (self.line, self.letters) = if lines > self.line { (0, 0) } else { (self.line - lines, self.letters) };
        }
    }

    /// Once a turn. `speed`: letters in a second, 0 for all at once. Where the screen has to stop, if it isn't at the end.
    pub fn go(&mut self, own: &[Own], blocks: &[Block], version: u32, columns: usize, speed: u32, now: u64) -> Option<Limit> {
        if self.done == Some(version) {
            return self.rests(version, now);
        }
        self.done = None;
        let quarter = 250_000 / u64::from(speed.max(1));
        self.due = self.due.max(now.saturating_sub(LATE_US));
        loop {
            // Their numbers don't always rise: a block whose guest is in front again comes down to the end.
            let here = own.iter().position(|o| o.id == self.id);
            let Some(n) = here.or_else(|| own.iter().position(|o| o.id > self.id)) else { return self.rests(version, now) };
            if own[n].id != self.id {
                (self.id, self.part, self.line, self.letters) = (own[n].id, 0, 0, 0);
            }
            let is_quick = speed == 0 || own[n].cleared || self.id <= self.hurry;
            // Letter by letter that would take too long for one turn.
            let step = if is_quick { self.all_of(&own[n], &blocks[n].parts) } else { self.look(&own[n], &blocks[n].parts, columns) };
            let took = match step {
                Step::End if n + 1 < own.len() => {
                    (self.id, self.part, self.line, self.letters) = (own[n + 1].id, 0, 0, 0);
                    continue;
                }
                Step::End => return self.rests(version, now),
                Step::On => continue,
                Step::Letter(_, quarters) => quarters * quarter,
                // The carriage has to go back, too.
                Step::Line => 8 * quarter,
            };
            if self.due > now {
                self.is_behind = true;
                return Some(Limit { block: n, part: self.part, line: self.line, letters: self.letters });
            }
            self.due += took;
            match step {
                Step::Line => (self.line, self.letters) = (self.line + 1, 0),
                _ => self.letters += 1,
            }
            self.sound(&step, now);
        }
    }

    /// Everything is there. What comes next begins at once.
    fn rests(&mut self, version: u32, now: u64) -> Option<Limit> {
        (self.is_behind, self.due, self.done) = (false, now, Some(version));
        None
    }

    fn sound(&mut self, step: &Step, now: u64) {
        let is_time = now >= self.ticked + TICK_US;
        match *step {
            Step::Line => (self.tick, self.ticked) = (Some(Tick::Line), now),
            Step::Letter(c, _) if is_time && !c.is_whitespace() => (self.tick, self.ticked) = (Some(Tick::Letter(c)), now),
            _ => (),
        }
    }

    pub fn take_tick(&mut self) -> Option<Tick> {
        self.tick.take()
    }

    fn next_part(&mut self) -> Step {
        (self.part, self.line, self.letters) = (self.part + 1, 0, 0);
        Step::On
    }

    fn all_of(&mut self, own: &Own, parts: &[Part]) -> Step {
        (self.part, self.line, self.letters) = match parts.last() {
            Some(_) if own.status => (parts.len() - 1, 0, 0),
            Some(Part::Text(lines)) if !lines.is_empty() => (parts.len() - 1, lines.len() - 1, length(&lines[lines.len() - 1])),
            _ => (parts.len(), 0, 0),
        };
        Step::End
    }

    fn look(&mut self, own: &Own, parts: &[Part], columns: usize) -> Step {
        if self.part > parts.len() {
            // Some went away.
            (self.part, self.line, self.letters) = (parts.len(), 0, 0);
        }
        let is_last = self.part + 1 >= parts.len();
        match parts.get(self.part) {
            None => Step::End,
            // What is to take its place comes from the beginning.
            Some(_) if own.status && is_last => {
                (self.line, self.letters) = (0, 0);
                Step::End
            }
            // A question is there at once: somebody is to answer.
            Some(Part::Text(lines)) if lines.len() <= 1 && matches!(parts.get(self.part + 1), Some(Part::Buttons(_))) => self.next_part(),
            Some(Part::Text(lines)) => match lines.get(self.line) {
                None if is_last => {
                    self.line = lines.len().saturating_sub(1);
                    self.letters = usize::MAX;
                    if lines.is_empty() { Step::End } else { self.end_of_line(lines, is_last) }
                }
                None => self.next_part(),
                Some(line) => match letter(line, self.letters) {
                    // The space between columns isn't waited for as long as letters are.
                    Some(' ') if self.letters > 0 && letter(line, self.letters - 1) == Some(' ') => Step::Letter(' ', 1),
                    Some(c) => Step::Letter(c, 4),
                    None => self.end_of_line(lines, is_last),
                },
            },
            Some(Part::Items(items)) => match items.get(self.line) {
                None => self.next_part(),
                Some(item) => match item_letter(item, self.letters) {
                    Some(c) => Step::Letter(c, 4),
                    None if (self.line + 1).is_multiple_of(grid_columns(items, columns)) => Step::Line,
                    None => {
                        (self.line, self.letters) = (self.line + 1, 0);
                        Step::On
                    }
                },
            },
            Some(_) => self.next_part(),
        }
    }

    /// The last one may still go on, so nothing is behind it before something is there.
    fn end_of_line(&mut self, lines: &[Line], is_last: bool) -> Step {
        self.letters = self.letters.min(length(&lines[self.line]));
        match () {
            _ if self.line + 1 < lines.len() => Step::Line,
            _ if is_last => Step::End,
            _ => self.next_part(),
        }
    }
}
