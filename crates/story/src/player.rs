//! A story and the person in front of it: lines are typed and can be changed, pages wait, and there is always a state to go on from.

use crate::{Fault, Machine, Snapshot, State, Stop, THEMES, Theme, screen::Typing};
use alloc::{
    collections::VecDeque,
    format,
    string::{String, ToString},
    vec::Vec,
};
use luneo_beam_home::Cells;

/// Moves that can be taken back, and the bytes for them.
const MOST_MOVES: usize = 50;
const MOST_BYTES: usize = 1 << 20;
/// Lines that the arrows bring back.
const MOST_LINES: usize = 50;
/// Keys that are kept for a story that is busy.
const MOST_EARLY: usize = 80;
/// Of a name for a state.
const LONGEST_NAME: usize = 30;
/// A tenth of a second, in microseconds.
const TENTH: u64 = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Escape,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
}

/// What only the shell can do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Want {
    /// Store this under the name: `Player::stored`.
    Store { name: String, state: Vec<u8> },
    /// `Player::fetched`
    Fetch { name: String },
    /// The story has ended by itself, or by a fault.
    Over(Option<Fault>),
}

enum Mode {
    Runs,
    Line { most: usize },
    Key,
    /// A name is typed, for this state or for one that is to be loaded.
    Name(Option<Vec<u8>>),
    /// The shell is at work.
    Waits,
    Over,
}

/// Before a line was typed: how it was then, and what is there of the line now.
struct Move {
    state: Snapshot,
    screen: Vec<u8>,
    prompt: String,
    typed: String,
}

pub struct Player {
    machine: Machine,
    mode: Mode,
    theme: usize,
    typed: Vec<char>,
    cursor: usize,
    /// Keys that came while the story was busy.
    early: VecDeque<Key>,
    /// Lines from before, the newest first, and the one that is shown.
    lines: VecDeque<String>,
    shown: Option<usize>,
    /// The last row says that there is more.
    more: bool,
    moves: VecDeque<Move>,
    /// A state while a key is waited for: there is no line then.
    at_key: Option<(Snapshot, Vec<u8>)>,
    /// When the story wants to do something although nobody has typed, and whether it is just at it.
    due: Option<u64>,
    ticks: bool,
    /// The number of what it has asked for.
    asked: Option<u32>,
    now: u64,
    names: Vec<String>,
    /// Something was typed since `keep` was asked for last.
    fresh: bool,
    changed: bool,
}

impl Player {
    pub fn new(file: Vec<u8>, columns: usize, rows: usize, seed: u32, theme: usize) -> Result<Self, Fault> {
        let theme = theme.min(THEMES.len() - 1);
        Ok(Self {
            machine: Machine::new(file, columns, rows, seed, !THEMES[theme].is_mono)?,
            mode: Mode::Runs, theme, typed: Vec::new(), cursor: 0, early: VecDeque::new(), lines: VecDeque::new(), shown: None, more: false, moves: VecDeque::new(), at_key: None, due: None, ticks: false, asked: None, now: 0, names: Vec::new(), fresh: false, changed: true,
        })
    }

    /// Release, date and sum of the story, as a name: `119-880429-a99b`.
    pub fn identity(&self) -> String {
        let id = self.machine.memory.identity();
        let date: String = id[2..8].iter().map(|b| if b.is_ascii_alphanumeric() { *b as char } else { '0' }).collect();
        format!("{}-{date}-{:02x}{:02x}", u16::from_be_bytes([id[0], id[1]]), id[8], id[9])
    }

    /// The states that there are, for whoever loads one.
    pub fn set_names(&mut self, names: Vec<String>) {
        self.names = names;
    }

    pub fn theme(&self) -> &'static Theme {
        &THEMES[self.theme]
    }

    pub fn next_theme(&mut self) -> &'static Theme {
        self.theme = (self.theme + 1) % THEMES.len();
        self.machine.set_colours(!THEMES[self.theme].is_mono);
        self.changed = true;
        self.theme()
    }

    /// Sounds since the last call: `true` a high one.
    pub fn bleeps(&mut self) -> Vec<bool> {
        self.machine.bleeps()
    }

    pub fn resize(&mut self, columns: usize, rows: usize) {
        self.machine.resize(columns, rows);
    }

    /// Whether a person has to do something before anything goes on.
    pub fn is_waiting(&self) -> bool {
        self.more || matches!(self.mode, Mode::Line { .. } | Mode::Key | Mode::Name(_) | Mode::Over)
    }

    /// A name is asked for: Escape means only that.
    pub fn is_naming(&self) -> bool {
        matches!(self.mode, Mode::Name(_))
    }

    /// Some lines back, or on again.
    pub fn wheel(&mut self, up: bool) {
        self.machine.screen.look_back(if up { 3 } else { -3 });
    }

    /// Goes on from a state that `keep` gave. `false`: it isn't one, and the story begins.
    pub fn go_on(&mut self, file: &[u8]) -> bool {
        let Some(State { snapshot, screen: Some(screen) }) = State::read(file, &self.machine.memory) else { return false };
        if !self.machine.go_to(&snapshot) {
            return false;
        }
        if !self.machine.screen.show(&screen) {
            // The text is lost, not the story.
            self.machine.screen.reset();
            self.say("[Your story goes on.]\n\n>");
        }
        (self.mode, self.fresh) = (Mode::Runs, false);
        true
    }

    /// What `go_on` takes: where the person is now. `None`: nothing was typed yet, or the story has come to nothing that could be kept.
    /// `ended`: by itself. Then it is the moment before somebody said that they want to quit.
    pub fn keep(&mut self, ended: bool) -> Option<Vec<u8>> {
        self.fresh = false;
        let story = &self.machine.memory;
        if let Some((state, screen)) = self.at_key.as_ref().filter(|_| !ended) {
            return Some(state.pack(story, screen));
        }
        let quits = |m: &&Move| matches!(m.typed.trim().trim_end_matches('.').to_lowercase().as_str(), "quit" | "q");
        // Whoever quits is asked once more, and answers.
        let one = if ended { self.moves.iter().rev().take(2).rfind(quits) } else { None };
        one.or(self.moves.back()).map(|m| m.state.pack(story, &m.screen))
    }

    /// Whether there is something new for `keep`.
    pub fn is_fresh(&self) -> bool {
        self.fresh
    }

    fn say(&mut self, words: &str) {
        words.chars().for_each(|c| self.machine.screen.put(c));
    }

    /// Goes on for so many instructions. Microseconds that only grow.
    pub fn turn(&mut self, now: u64, fuel: u32) -> Option<Want> {
        self.now = now;
        if self.more {
            return None;
        }
        if self.can_take()
            && let Some(key) = self.early.pop_front()
        {
            return self.key(key);
        }
        match self.mode {
            Mode::Name(_) | Mode::Waits | Mode::Over => return None,
            Mode::Line { .. } | Mode::Key if !self.ticks => {
                if self.due.is_none_or(|due| now < due) {
                    return None;
                }
                let typed: String = self.typed.iter().collect();
                self.machine.tick(&typed);
                self.ticks = true;
            }
            _ => (),
        }
        let stop = self.machine.run(fuel);
        if self.ticks && !self.machine.is_asking() {
            // What the story did meanwhile was the end of the line.
            (self.mode, self.ticks, self.due, self.at_key) = (Mode::Runs, false, None, None);
            self.typed.clear();
            self.cursor = 0;
        }
        match stop {
            Stop::Fuel => None,
            Stop::More => {
                (self.more, self.changed) = (true, true);
                self.early.clear();
                None
            }
            Stop::Line { most, begun, tenths } => {
                self.due = (tenths > 0).then(|| now + tenths as u64 * TENTH);
                if self.is_new() {
                    self.machine.screen.take_back(&begun);
                    self.typed = begun.chars().collect();
                    (self.cursor, self.shown, self.at_key) = (self.typed.len(), None, None);
                    self.mode = Mode::Line { most };
                    self.begin_move();
                }
                self.changed = true;
                None
            }
            Stop::Key { tenths } => {
                self.due = (tenths > 0).then(|| now + tenths as u64 * TENTH);
                if self.is_new() {
                    self.mode = Mode::Key;
                    self.at_key = self.machine.here().map(|s| (s, self.machine.screen.keep()));
                }
                self.changed = true;
                None
            }
            Stop::Save(state) => {
                self.ask_name(Some(state));
                None
            }
            Stop::Load => {
                self.ask_name(None);
                None
            }
            Stop::Over => {
                self.mode = Mode::Over;
                Some(Want::Over(None))
            }
            Stop::Broken(fault) => {
                self.mode = Mode::Over;
                Some(Want::Over(Some(fault)))
            }
        }
    }

    /// Whether the story asks for something else than before its time was over.
    fn is_new(&mut self) -> bool {
        self.ticks = false;
        let asked = Some(self.machine.asked());
        core::mem::replace(&mut self.asked, asked) != asked
    }

    fn begin_move(&mut self) {
        let Some(state) = self.machine.here() else { return };
        let (screen, prompt) = (self.machine.screen.keep(), self.machine.screen.prompt());
        self.moves.push_back(Move { state, screen, prompt, typed: String::new() });
        let bytes = |moves: &VecDeque<Move>| moves.iter().map(|m| m.state.len() + m.screen.len()).sum::<usize>();
        while self.moves.len() > 1 && (self.moves.len() > MOST_MOVES || bytes(&self.moves) > MOST_BYTES) {
            self.moves.pop_front();
        }
    }

    // States.

    fn ask_name(&mut self, state: Option<Vec<u8>>) {
        let usual = self.names.first().cloned();
        let words = match (&state, usual) {
            (Some(_), usual) => format!("\nSave under which name? [{}] ", usual.as_deref().unwrap_or("1")),
            (None, None) => {
                self.say("\n[There is no saved game yet.]\n");
                self.machine.load(None);
                self.mode = Mode::Runs;
                return;
            }
            (None, Some(usual)) => format!("\nSaved: {}\nGo back to which one? [{usual}] ", self.names.join(", ")),
        };
        self.say(&words);
        self.mode = Mode::Name(state);
        (self.typed, self.cursor, self.changed) = (Vec::new(), 0, true);
    }

    fn named(&mut self, state: Option<Vec<u8>>, name: Option<String>) -> Option<Want> {
        self.mode = Mode::Runs;
        let Some(name) = name else {
            self.say("\n");
            if state.is_some() { self.machine.saved(false) } else { _ = self.machine.load(None) }
            return None;
        };
        self.mode = Mode::Waits;
        Some(match state {
            Some(state) => Want::Store { name, state },
            None => Want::Fetch { name },
        })
    }

    /// What became of `Want::Store`.
    pub fn stored(&mut self, name: &str, done: Result<(), String>) {
        match &done {
            Ok(()) => {
                self.names.retain(|n| !n.eq_ignore_ascii_case(name));
                self.names.insert(0, name.to_string());
            }
            Err(why) => self.say(&format!("[Not saved: {why}]\n")),
        }
        self.machine.saved(done.is_ok());
        self.mode = Mode::Runs;
    }

    /// What became of `Want::Fetch`.
    pub fn fetched(&mut self, file: Result<Vec<u8>, String>) {
        let state = file.and_then(|f| State::read(&f, &self.machine.memory).filter(|s| s.screen.is_none()).ok_or_else(|| "it isn't one of this story".to_string()));
        if let Err(why) = &state {
            self.say(&format!("[Not loaded: {why}]\n"));
        }
        self.machine.load(state.ok().map(|s| s.snapshot).as_ref());
        self.mode = Mode::Runs;
    }

    // Keys.

    /// Somebody is asked, and the story does nothing in between.
    fn can_take(&self) -> bool {
        matches!(self.mode, Mode::Line { .. } | Mode::Key | Mode::Name(_)) && !self.ticks
    }

    pub fn key(&mut self, key: Key) -> Option<Want> {
        self.machine.stir_with(self.now as u32);
        self.changed = true;
        let page = self.machine.screen.page() as isize;
        if self.more {
            // Also a letter: nobody can type yet.
            self.machine.screen.turn_page();
            self.more = self.machine.screen.is_full();
            return None;
        }
        if !self.can_take() {
            if self.early.len() < MOST_EARLY {
                self.early.push_back(key);
            }
            return None;
        }
        match key {
            Key::PageUp => {
                self.machine.screen.look_back(page);
                return None;
            }
            Key::PageDown => {
                self.machine.screen.look_back(-page);
                return None;
            }
            _ => self.machine.screen.look_on(),
        }
        match &self.mode {
            Mode::Key => self.one_key(key),
            Mode::Line { most } => {
                let most = *most;
                self.edit(key, most);
                let code = code_of(key);
                if code != 0 && self.machine.ends_line(code) {
                    self.enter(code);
                }
            }
            Mode::Name(_) if matches!(key, Key::Enter | Key::Escape) => {
                let Mode::Name(state) = core::mem::replace(&mut self.mode, Mode::Runs) else { return None };
                let typed: String = core::mem::take(&mut self.typed).into_iter().collect();
                self.cursor = 0;
                if key == Key::Escape {
                    return self.named(state, None);
                }
                let name = clean(&typed);
                let name = if name.is_empty() { self.names.first().cloned().unwrap_or("1".to_string()) } else { name };
                self.machine.screen.read();
                self.say(&format!("{name}\n"));
                return self.named(state, Some(name));
            }
            Mode::Name(_) => self.edit(key, LONGEST_NAME),
            Mode::Runs | Mode::Waits | Mode::Over => (),
        }
        None
    }

    fn one_key(&mut self, key: Key) {
        let code = match key {
            Key::Char(c) => self.machine.memory.code(c).unwrap_or(0),
            _ => code_of(key).into(),
        };
        if code != 0 {
            self.machine.screen.read();
            (self.mode, self.due, self.at_key, self.fresh) = (Mode::Runs, None, None, true);
            self.machine.key(code);
        }
    }

    fn edit(&mut self, key: Key, most: usize) {
        match key {
            Key::Char(c) if self.typed.len() < most && self.machine.memory.code(c).is_some_and(|c| c >= 32) => {
                self.typed.insert(self.cursor, c);
                self.cursor += 1;
            }
            Key::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.typed.remove(self.cursor);
            }
            Key::Delete if self.cursor < self.typed.len() => _ = self.typed.remove(self.cursor),
            Key::Left => self.cursor = self.cursor.saturating_sub(1),
            Key::Right => self.cursor = (self.cursor + 1).min(self.typed.len()),
            Key::Home => self.cursor = 0,
            Key::End => self.cursor = self.typed.len(),
            Key::Up | Key::Down if matches!(self.mode, Mode::Line { .. }) => {
                let next = match (key, self.shown) {
                    (Key::Up, None) => Some(0),
                    (Key::Up, Some(n)) => Some(n + 1),
                    (_, n) => n.and_then(|n| n.checked_sub(1)),
                };
                if let Some(line) = next.map_or(Some(""), |n| self.lines.get(n).map(String::as_str)) {
                    self.typed = line.chars().take(most).collect();
                    (self.cursor, self.shown) = (self.typed.len(), next);
                }
            }
            _ => (),
        }
    }

    fn enter(&mut self, code: u8) {
        let typed: String = core::mem::take(&mut self.typed).into_iter().collect();
        (self.cursor, self.mode, self.due, self.fresh) = (0, Mode::Runs, None, true);
        self.machine.screen.read();
        self.say(&typed);
        if code == 13 {
            self.say("\n");
        }
        let line = typed.trim();
        if !line.is_empty() {
            self.lines.retain(|l| l != line);
            self.lines.push_front(line.to_string());
            self.lines.truncate(MOST_LINES);
        }
        if line.eq_ignore_ascii_case("undo") && !self.knows_undo() {
            return self.take_back();
        }
        if let Some(last) = self.moves.back_mut() {
            last.typed.clone_from(&typed);
        }
        self.machine.line(&typed, code);
    }

    /// Newer stories take moves back themselves, or have their own word about it.
    fn knows_undo(&self) -> bool {
        let memory = &self.machine.memory;
        memory.version >= 5 || memory.find(memory.dictionary(), b"undo").unwrap_or(0) != 0
    }

    fn take_back(&mut self) {
        // The last one is where one is now.
        if self.moves.len() < 2 {
            let prompt = self.moves.back().map_or(">".to_string(), |m| m.prompt.clone());
            self.say(&format!("[There is nothing to take back.]\n\n{prompt}"));
            // Asked again, it is the same move.
            self.moves.pop_back();
            if let Some(state) = self.machine.here() {
                self.machine.go_to(&state);
            }
            return;
        }
        self.moves.pop_back();
        if let Some(before) = self.moves.pop_back() {
            self.machine.go_to(&before.state);
            let what = if before.typed.trim().is_empty() { "One move".to_string() } else { format!("\"{}\"", before.typed.trim()) };
            self.say(&format!("[{what} is taken back.]\n\n{}", before.prompt));
        }
    }

    /// It is wanted again, although nothing has changed.
    pub fn redraw(&mut self) {
        self.changed = true;
    }

    /// The screen, if it has changed since the last time.
    pub fn look(&mut self) -> Option<Cells> {
        let changed = core::mem::take(&mut self.machine.screen.changed) | core::mem::take(&mut self.changed);
        if !changed {
            return None;
        }
        let is_open = matches!(self.mode, Mode::Line { .. } | Mode::Name(_) | Mode::Key) && !self.more;
        let typing = Typing { text: &self.typed, cursor: self.cursor, is_open: is_open && !self.machine.screen.is_back() };
        Some(self.machine.screen.draw(self.theme(), typing, self.more))
    }
}

/// The codes of keys that aren't letters, 0: it has none.
fn code_of(key: Key) -> u8 {
    match key {
        Key::Enter => 13,
        Key::Escape => 27,
        Key::Backspace | Key::Delete => 8,
        Key::Up => 129,
        Key::Down => 130,
        Key::Left => 131,
        Key::Right => 132,
        Key::F(n @ 1..=12) => 132 + n,
        _ => 0,
    }
}

/// A name that every card can have.
fn clean(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_control() || "/\\:*?\"<>|.".contains(c) { ' ' } else { c }).take(LONGEST_NAME).collect();
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}
