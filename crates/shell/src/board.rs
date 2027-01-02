//! The whole screen for a command: letters in colours, a list or a text to go through with keys, buttons and the mouse, small boxes that ask something.
//! `gopher`, `news` and `irc` are made of it. It is a [`Cells`] as the terminal of another computer has one, so it looks the same at the TV set and
//! over SSH.

use crate::{
    call::{Call, Did},
    meant::Perhaps,
    net::SECOND,
    path,
    work::{Ctx, Out, Res, idle, pause},
};
use alloc::{format, string::String, sync::Arc, vec, vec::Vec};
use core::{future::Future, pin::pin, task::Poll};
use flyback_classic::{flow, text::clean};
use flyback_files::is_name;
use flyback_home::{Cell, Cells, Letters};
use flyback_tty::{Held, Key, MouseAct, MouseButton};

const FRAME: u64 = SECOND / 60;
const ROWS: usize = 25;
/// The same between the bar and the status line.
const ROWS_BETWEEN: usize = 21;
/// What a line that is typed may have.
const LONGEST: usize = 400;

/// The amber of the shell, and a few others beside it that suit a tube.
const COLOURS: [u32; 12] = [0x0A_0602, 0xA8_6410, 0xFF_A820, 0xFF_E0A0, 0x3A_2408, 0x7C_D67C, 0x6C_C8D8, 0xF0_7898, 0x94_A8F8, 0xF0_E060, 0xF8_F4E8, 0x1C_1206];
pub const GROUND: u8 = 0;
pub const DIM: u8 = 1;
pub const NORMAL: u8 = 2;
pub const BRIGHT: u8 = 3;
pub const SHADE: u8 = 4;
pub const GREEN: u8 = 5;
pub const CYAN: u8 = 6;
pub const PINK: u8 = 7;
pub const BLUE: u8 = 8;
pub const YELLOW: u8 = 9;
pub const WHITE: u8 = 10;
pub const BOX: u8 = 11;

const EMPTY: Cell = Cell { letter: ' ', ink: NORMAL, paper: GROUND, underline: false, blink: false };

/// What somebody did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    Key(Key, Held),
    /// The button of a remote or a controller, and the right one of a mouse.
    Back,
    /// The mouse is on this cell, or clicked there.
    At { row: usize, column: usize, click: bool },
    Wheel { up: bool },
    /// The screen has another size now.
    Size,
}

pub struct Board {
    pub ctx: Ctx,
    pub columns: usize,
    pub rows: usize,
    /// What somebody has chosen for this one, else it is as the shell.
    letters: Option<usize>,
    cells: Vec<Cell>,
    pub cursor: Option<(usize, usize)>,
    drawn: u64,
    /// The bar and the status line stay.
    framed: bool,
    /// A box takes what is behind it back with it.
    waits: Option<Hand>,
    perhaps: Perhaps<Key>,
}

impl Board {
    pub fn open(ctx: &Ctx, command: &str) -> Res<Self> {
        if !ctx.screen || ctx.sure || ctx.port.borrow().call.is_some() {
            return Err(format!("{command}: it needs the screen and somebody in front of it"));
        }
        let mut board = Self { ctx: ctx.clone(), columns: 0, rows: 0, letters: None, cells: Vec::new(), cursor: None, drawn: 0, framed: false, waits: None, perhaps: Perhaps::default() };
        board.take();
        board.fit();
        Ok(board)
    }

    /// The same between the menu bar and the status line, which stay there.
    pub fn open_between(ctx: &Ctx, command: &str) -> Res<Self> {
        let mut board = Self::open(ctx, command)?;
        board.framed = true;
        board.fit();
        Ok(board)
    }

    /// For one question over what another one has drawn. That may be a program that lies: if its size isn't one of ours, the question has an empty screen.
    pub fn over(ctx: &Ctx, cells: &Cells) -> Self {
        let mut board = Self { ctx: ctx.clone(), columns: cells.columns, rows: cells.rows, letters: Some(cells.columns).filter(|c| [40, 80].contains(c)), cells: cells.cells.clone(), cursor: None, drawn: 0, framed: cells.framed, waits: None, perhaps: Perhaps::default() };
        board.take();
        board.fit();
        if board.cells.len() != board.columns * board.rows {
            board.clear();
        }
        board
    }

    /// Has the keys, also again after somebody else had them.
    pub fn take(&mut self) {
        self.ctx.port.borrow_mut().call = Some(Call::own());
    }

    pub fn now(&self) -> u64 {
        self.ctx.port.borrow().now
    }

    /// Somebody may have come in with another terminal. True: all is to be drawn anew.
    fn fit(&mut self) -> bool {
        let port = self.ctx.port.borrow();
        let (columns, rows) = match port.terminal {
            // The bar and the status line take a line each, where they fit.
            Some((columns, rows)) => (columns.clamp(20, 132), rows.saturating_sub(1 + self.framed as usize).clamp(10, 60)),
            None => (self.letters.unwrap_or(if (if port.screen > 0 { port.screen } else { self.ctx.columns }) < 60 { 40 } else { 80 }), if self.framed { ROWS_BETWEEN } else { ROWS }),
        };
        drop(port);
        if (columns, rows) == (self.columns, self.rows) {
            return false;
        }
        (self.columns, self.rows) = (columns, rows);
        self.clear();
        true
    }

    /// Large letters or small ones.
    pub fn turn_letters(&mut self) {
        self.letters = Some(if self.columns < 60 { 80 } else { 40 });
    }

    pub fn clear(&mut self) {
        self.cells = vec![EMPTY; self.columns * self.rows];
        self.cursor = None;
    }

    pub fn fill(&mut self, row: usize, from: usize, to: usize, letter: char, ink: u8, paper: u8) {
        if row < self.rows {
            let row = row * self.columns;
            let (from, to) = (from.min(self.columns), to.min(self.columns));
            self.cells[row + from..row + to.max(from)].fill(Cell { letter, ink, paper, ..EMPTY });
        }
    }

    /// Writes as far as there is room. The column behind it.
    pub fn text(&mut self, row: usize, column: usize, text: &str, ink: u8, paper: u8) -> usize {
        let mut at = column;
        for c in text.chars() {
            if at >= self.columns || row >= self.rows {
                break;
            }
            self.cells[row * self.columns + at] = Cell { letter: c, ink, paper, ..EMPTY };
            at += 1;
        }
        at
    }

    /// The same, with `…` if it doesn't fit before `end`.
    pub fn short(&mut self, row: usize, column: usize, end: usize, text: &str, ink: u8, paper: u8) -> usize {
        let room = end.saturating_sub(column);
        if text.chars().count() <= room {
            return self.text(row, column, text, ink, paper);
        }
        let some: String = text.chars().take(room.saturating_sub(1)).chain(['…']).collect();
        self.text(row, column, &some, ink, paper)
    }

    /// The bar at the top.
    pub fn title(&mut self, left: &str, right: &str) {
        // Below the menu bar it isn't a second bar.
        let (ink, paper) = if self.framed { (BRIGHT, GROUND) } else { (GROUND, NORMAL) };
        self.fill(0, 0, self.columns, ' ', ink, paper);
        let end = self.columns.saturating_sub(right.chars().count() + 1);
        self.text(0, end, right, if self.framed { DIM } else { ink }, paper);
        self.short(0, 1, end.saturating_sub(2), left, ink, paper);
    }

    /// The keys at the bottom: name and what it does. As many as fit.
    pub fn keys(&mut self, keys: &[(&str, &str)]) {
        let row = self.rows - 1;
        self.fill(row, 0, self.columns, ' ', DIM, SHADE);
        let mut at = 1;
        for (key, what) in keys {
            if at + key.chars().count() + what.chars().count() + 1 > self.columns {
                break;
            }
            at = self.text(row, at, key, BRIGHT, SHADE) + 1;
            at = self.text(row, at, what, NORMAL, SHADE) + 2;
        }
    }

    /// Instead of the keys.
    pub fn note(&mut self, words: &str) {
        let row = self.rows - 1;
        self.fill(row, 0, self.columns, ' ', DIM, SHADE);
        self.short(row, 1, self.columns, words, YELLOW, SHADE);
    }

    pub fn show(&mut self) {
        self.publish(true);
    }

    fn publish(&mut self, open: bool) {
        self.drawn = self.now();
        let cells = Cells { columns: self.columns, rows: self.rows, cells: self.cells.clone(), colours: COLOURS.into(), border: COLOURS[0], letters: Letters::Ansi, cursor: self.cursor, status: vec![], open, framed: self.framed, photo: None };
        self.ctx.out(Out::Cells(Arc::new(cells)));
    }

    /// Whether it is time to show something that goes on.
    pub fn is_due(&self) -> bool {
        self.now() >= self.drawn + FRAME * 6
    }

    /// The shell has the screen again. The last picture stays in what it said.
    pub fn leave(&mut self) {
        self.cursor = None;
        self.publish(false);
        self.ctx.port.borrow_mut().call = None;
    }

    /// What was done, if anything was.
    pub fn hand(&mut self) -> Option<Hand> {
        if let Some(hand) = self.waits.take() {
            return Some(hand);
        }
        if self.fit() {
            return Some(Hand::Size);
        }
        loop {
            let did = self.ctx.port.borrow_mut().call.as_mut()?.take()?;
            return Some(match did {
                None => Hand::Back,
                Some(Did::Key(key, held)) => Hand::Key(key, held),
                Some(Did::Mouse(mouse)) => match mouse.act {
                    MouseAct::Down(MouseButton::Left) => Hand::At { row: mouse.row, column: mouse.column, click: true },
                    MouseAct::Down(MouseButton::Right) => Hand::Back,
                    MouseAct::Move(None) => Hand::At { row: mouse.row, column: mouse.column, click: false },
                    MouseAct::Wheel { up } => Hand::Wheel { up },
                    _ => continue,
                },
            });
        }
    }

    pub async fn wait(&mut self) -> Hand {
        loop {
            if let Some(hand) = self.hand() {
                return hand;
            }
            idle().await;
        }
    }

    /// The same for a question, which no key answers that was held already. `letters`: they answer it, too.
    async fn answer(&mut self, letters: bool) -> Hand {
        loop {
            if let Some(key) = self.perhaps.due(None, self.now()) {
                return Hand::Key(key, Held::default());
            }
            let Some(hand) = self.hand() else {
                idle().await;
                continue;
            };
            let Hand::Key(key, held) = hand else { return hand };
            if let Some(before) = self.perhaps.due(Some(key), self.now()) {
                self.waits = Some(hand);
                return Hand::Key(before, Held::default());
            }
            let answers = key == Key::Enter || letters && !held.ctrl && matches!(key, Key::Char(_));
            if !answers || self.perhaps.counts(key, held.how, self.now()) {
                return hand;
            }
        }
    }

    /// Whether somebody wants it to stop; whatever else was typed is forgotten.
    pub fn is_stopped(&mut self) -> bool {
        let (mut stops, mut size) = (false, None);
        while let Some(hand) = self.hand() {
            stops |= is_escape(hand);
            size = size.or(Some(hand).filter(|h| *h == Hand::Size));
        }
        self.waits = size;
        stops
    }

    /// Whether somebody has pressed something, whatever it is. The mouse on its way is nothing.
    pub fn is_touched(&mut self) -> bool {
        let (mut touched, mut size) = (false, None);
        while let Some(hand) = self.hand() {
            touched |= matches!(hand, Hand::Key(..) | Hand::Back | Hand::At { click: true, .. });
            size = size.or(Some(hand).filter(|h| *h == Hand::Size));
        }
        self.waits = size;
        touched
    }

    /// Goes on with this until it is done. `None`: somebody didn't want to wait.
    pub async fn until<T>(&mut self, work: impl Future<Output = T>) -> Option<T> {
        let mut work = pin!(work);
        core::future::poll_fn(|cx| match work.as_mut().poll(cx) {
            Poll::Ready(done) => Poll::Ready(Some(done)),
            Poll::Pending if self.is_stopped() => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        })
        .await
    }

    /// A frame with room for so much inside, in the middle. Row and column of its inside.
    fn frame(&mut self, title: &str, rows: usize, columns: usize) -> (usize, usize) {
        let (columns, rows) = (columns.min(self.columns.saturating_sub(4)), rows.min(self.rows.saturating_sub(2)));
        let (top, left) = ((self.rows - rows - 2) / 2, (self.columns - columns - 4) / 2);
        let right = left + columns + 3;
        for row in top..top + rows + 2 {
            let (a, b, c) = match row {
                r if r == top => ('╔', '═', '╗'),
                r if r == top + rows + 1 => ('╚', '═', '╝'),
                _ => ('║', ' ', '║'),
            };
            self.fill(row, left, left + 1, a, NORMAL, BOX);
            self.fill(row, left + 1, right, b, NORMAL, BOX);
            self.fill(row, right, right + 1, c, NORMAL, BOX);
        }
        if !title.is_empty() {
            let title = format!(" {} ", title.chars().take(columns.saturating_sub(2)).collect::<String>());
            self.text(top, left + 2, &title, BRIGHT, BOX);
        }
        (top + 1, left + 2)
    }

    /// One of a few, in a box. `None`: none of them.
    pub async fn choose(&mut self, title: &str, words: &str, choices: &[&str]) -> Option<usize> {
        self.perhaps.forget();
        let (behind, cursor) = (self.cells.clone(), self.cursor.take());
        let most = self.columns.saturating_sub(4);
        let mut lines = Vec::new();
        if !words.is_empty() {
            flow::wrap(words, most.min(44), |l| lines.push(l));
            lines.push(String::new());
        }
        let len = |t: &str| t.chars().count();
        let width = lines.iter().map(|l| len(l)).chain(choices.iter().map(|c| len(c) + 4)).chain([len(title) + 2, 16]).max().unwrap_or(0);
        let (top, left) = self.frame(title, lines.len() + choices.len(), width);
        for (i, line) in lines.iter().enumerate() {
            self.text(top + i, left, line, NORMAL, BOX);
        }
        let first = top + lines.len();
        let mut now = 0;
        let answer = loop {
            for (i, choice) in choices.iter().enumerate() {
                let (ink, paper) = if i == now { (GROUND, NORMAL) } else { (BRIGHT, BOX) };
                self.fill(first + i, left, left + width.min(most), ' ', ink, paper);
                self.short(first + i, left + 2, left + width.min(most), choice, ink, paper);
            }
            self.show();
            match self.answer(true).await {
                Hand::Key(Key::Up, _) => now = now.checked_sub(1).unwrap_or(choices.len() - 1),
                Hand::Key(Key::Down | Key::Tab, _) => now = (now + 1) % choices.len(),
                Hand::Key(Key::Enter, _) => break Some(now),
                Hand::Key(Key::Char(c), held) if !held.ctrl => {
                    // By its first letter.
                    if let Some(i) = choices.iter().position(|t| t.chars().next().is_some_and(|t| t.eq_ignore_ascii_case(&c))) {
                        break Some(i);
                    }
                }
                Hand::At { row, column, click } => match (row.checked_sub(first).filter(|r| *r < choices.len()), click) {
                    (Some(i), _) if (left..left + width).contains(&column) => {
                        now = i;
                        if click {
                            break Some(i);
                        }
                    }
                    (_, true) => break None,
                    _ => (),
                },
                Hand::Size => {
                    self.waits = Some(Hand::Size);
                    break None;
                }
                hand if is_escape(hand) => break None,
                _ => (),
            }
        };
        if behind.len() == self.cells.len() {
            (self.cells, self.cursor) = (behind, cursor);
        }
        self.show();
        answer
    }

    /// Something didn't work.
    pub async fn tell(&mut self, why: &str) {
        self.choose("Sorry", why, &["OK"]).await;
    }

    /// Where a file of this name may go; `None`: nowhere.
    pub async fn place(&mut self, name: &str, other: &str) -> Res<Option<(String, bool)>> {
        let name = if is_name(name) { name } else { other };
        let Some(typed) = self.ask("Save as:", name, false).await else { return Ok(None) };
        let mut to = self.ctx.whole(&typed);
        if self.ctx.look(&to).await?.is_some_and(|f| f.is_folder()) {
            to = path::join(&to, name);
        }
        let over = self.ctx.look(&to).await?.is_some();
        if over && self.choose("Save", &format!("{} is there already. Replace it?", path::shown(&to)), &["Keep", "Replace"]).await != Some(1) {
            return Ok(None);
        }
        Ok(Some((to, over)))
    }

    /// A line that somebody types, at the bottom. `None`: nothing.
    pub async fn ask(&mut self, question: &str, before: &str, secret: bool) -> Option<String> {
        let row = self.rows - 1;
        let (behind, cursor): (Vec<Cell>, _) = (self.cells.clone(), self.cursor);
        let mut line = Typed::new(before);
        self.perhaps.forget();
        let answer = loop {
            self.fill(row, 0, self.columns, ' ', NORMAL, SHADE);
            let at = self.short(row, 1, self.columns * 2 / 3, question, YELLOW, SHADE) + 1;
            line.draw(self, row, at, secret);
            self.show();
            match self.answer(false).await {
                Hand::Key(Key::Enter, _) => break Some(line.text()).filter(|t| !t.is_empty()),
                Hand::Size => {
                    self.waits = Some(Hand::Size);
                    break None;
                }
                Hand::Key(key, held) if !is_escape(Hand::Key(key, held)) => line.key(key, held),
                Hand::At { .. } | Hand::Wheel { .. } => (),
                _ => break None,
            }
        };
        if behind.len() == self.cells.len() {
            (self.cells, self.cursor) = (behind, cursor);
        }
        answer
    }
}

/// Enough of this.
pub fn is_escape(hand: Hand) -> bool {
    matches!(hand, Hand::Back | Hand::Key(Key::Escape, _)) || matches!(hand, Hand::Key(Key::Char('c'), held) if held.ctrl)
}

/// A line that is being typed.
#[derive(Default)]
pub struct Typed {
    line: Vec<char>,
    at: usize,
}

impl Typed {
    pub fn new(text: &str) -> Self {
        let line: Vec<char> = text.chars().collect();
        Self { at: line.len(), line }
    }

    pub fn text(&self) -> String {
        self.line.iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.line.is_empty()
    }

    pub fn key(&mut self, key: Key, held: Held) {
        match key {
            Key::Char('u') if held.ctrl => *self = Self::default(),
            Key::Char(c) if !held.ctrl && !c.is_control() && self.line.len() < LONGEST => {
                self.line.insert(self.at, c);
                self.at += 1;
            }
            Key::Backspace if self.at > 0 => {
                self.at -= 1;
                self.line.remove(self.at);
            }
            Key::Delete if self.at < self.line.len() => {
                self.line.remove(self.at);
            }
            Key::Left => self.at = self.at.saturating_sub(1),
            Key::Right => self.at = (self.at + 1).min(self.line.len()),
            Key::Home => self.at = 0,
            Key::End => self.at = self.line.len(),
            _ => (),
        }
    }

    /// From this column to the end of the row, so that the cursor is in sight.
    pub fn draw(&self, board: &mut Board, row: usize, column: usize, secret: bool) {
        let room = board.columns.saturating_sub(column + 1).max(1);
        let from = self.at.saturating_sub(room);
        let some: String = self.line[from..].iter().take(room).map(|c| if secret { '*' } else { *c }).collect();
        board.text(row, column, &some, WHITE, SHADE);
        board.cursor = Some((row, (column + self.at - from).min(board.columns - 1)));
    }
}

/// A row of a list or a text.
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub spans: Vec<(u8, String)>,
    /// What it belongs to that can be chosen.
    pub pick: Option<usize>,
}

impl Row {
    pub fn new(ink: u8, text: impl Into<String>) -> Self {
        Self { spans: vec![(ink, text.into())], pick: None }
    }

    fn has(&self, wanted: &str) -> bool {
        self.spans.iter().any(|s| s.1.to_lowercase().contains(wanted))
    }
}

/// Goes through rows: those that can be chosen, and those to read.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub rows: Vec<Row>,
    pub top: usize,
    /// What is chosen.
    pub at: Option<usize>,
    /// Rows that are in sight, and where they begin on the board.
    height: usize,
    first: usize,
}

/// So many lines are laid out in one turn, by and large: a long text takes many, and nobody else waits for it.
pub const AT_ONCE: usize = 64;

/// The lines of a text as rows. `ink` is asked for each of them, in their order.
pub async fn flowed(text: &str, columns: usize, mut ink: impl FnMut(&str) -> u8) -> Vec<Row> {
    let (mut all, mut some, mut bytes) = (Vec::new(), Vec::new(), 0);
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        some.push(line);
        bytes += line.len();
        // Paragraphs stay whole, if they have an end.
        let is_much = some.len() >= AT_ONCE && line.trim().is_empty() || some.len() >= 4 * AT_ONCE || bytes > 16 << 10;
        if is_much || lines.peek().is_none() {
            // Nothing that isn't a letter gets further than here, wherever the text is from.
            let lines: Vec<String> = some.drain(..).map(clean).collect();
            all.extend(flow::flow(lines.iter().map(String::as_str), columns).into_iter().map(|l| Row::new(ink(&l), l)));
            bytes = 0;
            pause().await;
        }
    }
    all
}

impl View {
    pub fn new(rows: Vec<Row>) -> Self {
        let at = rows.iter().find_map(|r| r.pick);
        Self { rows, at, ..Self::default() }
    }

    /// New rows for the same things.
    pub fn renew(&mut self, rows: Vec<Row>) {
        let part = self.top as f64 / self.rows.len().max(1) as f64;
        self.rows = rows;
        self.top = (part * self.rows.len() as f64) as usize;
        if self.at.is_none_or(|a| self.place(a).is_none()) {
            self.at = self.rows.iter().find_map(|r| r.pick);
        }
        self.see();
    }

    /// The rows of a thing.
    fn place(&self, pick: usize) -> Option<(usize, usize)> {
        let first = self.rows.iter().position(|r| r.pick == Some(pick))?;
        Some((first, first + self.rows[first..].iter().take_while(|r| r.pick == Some(pick)).count()))
    }

    fn last_top(&self) -> usize {
        self.rows.len().saturating_sub(self.height)
    }

    /// Moves so that what is chosen can be seen.
    pub fn see(&mut self) {
        if let Some((from, to)) = self.at.and_then(|a| self.place(a)) {
            self.top = self.top.max(to.saturating_sub(self.height)).min(from);
        }
        self.top = self.top.min(self.last_top());
    }

    /// The last rows.
    pub fn end(&mut self) {
        self.top = self.last_top();
    }

    pub fn choose(&mut self, pick: usize) {
        self.at = Some(pick);
        self.see();
    }

    fn is_seen(&self, pick: usize) -> bool {
        self.place(pick).is_some_and(|(from, to)| from >= self.top && to <= self.top + self.height)
    }

    fn scroll(&mut self, by: isize) {
        self.top = self.top.saturating_add_signed(by).min(self.last_top());
        if self.at.is_some_and(|a| !self.is_seen(a)) {
            let seen = self.rows.iter().skip(self.top).take(self.height).filter_map(|r| r.pick);
            // The one that is nearest to where it went out.
            let next = if by > 0 { seen.clone().find(|p| self.is_seen(*p)) } else { seen.clone().rfind(|p| self.is_seen(*p)) };
            self.at = next.or(self.at);
        }
    }

    /// To the next thing, or the next row if it is far.
    fn step(&mut self, down: bool) {
        let place = self.at.filter(|a| self.is_seen(*a)).and_then(|a| self.place(a));
        let next = match (place, down) {
            (Some((_, to)), true) => self.rows[to..].iter().find_map(|r| r.pick),
            (Some((from, _)), false) => self.rows[..from].iter().rev().find_map(|r| r.pick),
            (None, true) => self.rows[self.top.min(self.rows.len())..].iter().find_map(|r| r.pick),
            (None, false) => self.rows[..(self.top + self.height).min(self.rows.len())].iter().rev().find_map(|r| r.pick),
        };
        let by = if down { 1 } else { -1 };
        let near = |v: &Self, p: usize| v.place(p).is_some_and(|(from, to)| if down { to <= v.top + v.height + 2 } else { from + 2 >= v.top });
        match next.filter(|n| near(self, *n)) {
            Some(next) => self.choose(next),
            None => self.scroll(by),
        }
        // At the first one, what stands above it.
        if !down && next.is_none() {
            self.top = self.top.saturating_sub(1);
        }
    }

    /// True: it was for this.
    pub fn key(&mut self, key: Key) -> bool {
        let page = self.height.saturating_sub(2).max(1) as isize;
        match key {
            Key::Up => self.step(false),
            Key::Down => self.step(true),
            Key::PageUp => self.scroll(-page),
            Key::PageDown | Key::Char(' ') => self.scroll(page),
            Key::Home => {
                self.scroll(isize::MIN / 2);
                self.at = self.rows.iter().find_map(|r| r.pick).or(self.at);
            }
            Key::End => {
                self.scroll(isize::MAX / 2);
                self.at = self.rows.iter().rev().find_map(|r| r.pick).or(self.at);
            }
            _ => return false,
        }
        true
    }

    pub fn wheel(&mut self, up: bool) {
        self.scroll(if up { -3 } else { 3 });
    }

    /// What is in this row of the board.
    pub fn hit(&mut self, row: usize) -> Option<usize> {
        let pick = self.rows.get(self.top + row.checked_sub(self.first).filter(|r| *r < self.height)?)?.pick?;
        self.at = Some(pick);
        Some(pick)
    }

    /// The next row with these letters, behind the one that is on top.
    pub fn find(&mut self, wanted: &str) -> bool {
        let wanted = wanted.to_lowercase();
        let from = self.top + 1;
        let n = self.rows.len();
        let Some(row) = (0..n).map(|i| (from + i) % n).find(|i| self.rows[*i].has(&wanted)) else { return false };
        self.top = row.min(self.last_top());
        if let Some(pick) = self.rows[row].pick {
            self.choose(pick);
        }
        true
    }

    pub fn is_at_end(&self) -> bool {
        self.top >= self.last_top()
    }

    /// How far somebody is, for the bar at the top.
    pub fn part(&self) -> String {
        match self.last_top() {
            0 => "all".into(),
            last => format!("{} %", self.top * 100 / last),
        }
    }

    pub fn draw(&mut self, board: &mut Board, first: usize, height: usize) {
        let moved = self.height != height;
        (self.first, self.height) = (first, height);
        if moved {
            self.see();
        }
        self.top = self.top.min(self.last_top());
        for i in 0..height {
            let row = self.rows.get(self.top + i);
            let is_at = row.is_some_and(|r| r.pick.is_some() && r.pick == self.at);
            let paper = if is_at { NORMAL } else { GROUND };
            board.fill(first + i, 0, board.columns, ' ', NORMAL, paper);
            let mut at = 0;
            for (ink, text) in row.iter().flat_map(|r| &r.spans) {
                at = board.text(first + i, at, text, if is_at { GROUND } else { *ink }, paper);
            }
        }
    }
}
