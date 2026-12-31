//! The computer of the night desk, in the cellar of an observatory. It isn't in the help: whoever finds it, finds it.
//!
//! Like the text of `less` it has the whole screen and the keys as long as it is there.

use crate::{keys::Key, text, work::{Ctx, Res, pause}};
use alloc::{boxed::Box, collections::VecDeque, format, string::{String, ToString}, vec, vec::Vec};
use core::{future::{Future, poll_fn}, mem::take, pin::Pin, task::Poll};
use luneo_beam_home::{Ink, Page as Sight, Row, Tick};

/// Between two letters.
const LETTER_US: u64 = 28_000;
const BREATH_US: u64 = 450_000;
/// Lines that are kept.
const MOST: usize = 200;
const LONGEST_NAME: usize = 16;
/// Of the chart, in letters.
const WIDE: usize = 72;
const HIGH: usize = 18;

/// It was left.
struct Over;
type Goes<T> = Result<T, Over>;

#[derive(Default)]
pub struct Stage {
    size: (usize, usize),
    lines: Vec<String>,
    /// Instead of the lines.
    chart: Option<Vec<String>>,
    /// What somebody types, while it waits for that, and what the arrows offer.
    typing: Option<String>,
    offers: Vec<String>,
    offer: usize,
    entered: Option<String>,
    hurry: bool,
    over: bool,
    changed: bool,
    pub tick: Option<Tick>,
}

impl Stage {
    pub fn is_idle(&self) -> bool {
        self.typing.is_some() && !self.over
    }

    pub fn leave(&mut self) {
        self.over = true;
    }

    pub fn key(&mut self, key: Key) {
        self.changed = true;
        if matches!(key, Key::Escape | Key::Ctrl('c')) {
            return self.over = true;
        }
        let Some(typing) = &mut self.typing else { return self.hurry = true };
        match key {
            Key::Enter => (self.entered, self.offer) = (self.typing.take(), 0),
            Key::Backspace { .. } => _ = typing.pop(),
            Key::Char(c) if !c.is_control() && typing.chars().count() < LONGEST_NAME => typing.extend(c.to_uppercase()),
            Key::Up { .. } | Key::Down { .. } if !self.offers.is_empty() => {
                let all = self.offers.len();
                let first = typing.is_empty();
                self.offer = match key {
                    Key::Down { .. } if first => 0,
                    Key::Down { .. } => (self.offer + 1) % all,
                    _ if first => all - 1,
                    _ => (self.offer + all - 1) % all,
                };
                *typing = self.offers[self.offer].clone();
            }
            _ => return,
        }
        self.tick = Some(Tick::Key);
    }

    /// What is in sight, if that is something else than before.
    pub fn look(&mut self, columns: usize, rows: usize) -> Option<Sight> {
        let size = (columns.clamp(1, 400), rows.clamp(1, 200));
        if !take(&mut self.changed) && self.size == size {
            return None;
        }
        self.size = size;
        let mut all: Vec<String> = self.chart.clone().unwrap_or_else(|| self.lines.clone());
        if self.chart.is_none() {
            if all.is_empty() {
                all.push(String::new());
            }
            if let (Some(last), Some(typing)) = (all.last_mut(), &self.typing) {
                *last += typing;
            }
        }
        let from = all.len().saturating_sub(size.1);
        let shown = &all[from..];
        let cursor = self.chart.is_none().then(|| (shown.len() - 1, shown.last().map_or(0, |l| l.chars().count()).min(size.0 - 1)));
        let rows = shown.iter().map(|l| Row { line: text::line(Ink::Normal, l.chars().take(size.0).collect::<String>()), ..Row::default() }).collect();
        Some(Sight { rows, cursor, whole: true, ..Sight::default() })
    }
}

/// On the stage, as long as it is there.
fn with<T>(ctx: &Ctx, act: impl FnOnce(&mut Stage) -> T) -> Goes<T> {
    ctx.port.borrow_mut().stage.as_mut().filter(|s| !s.over).map(act).ok_or(Over)
}

/// So long, or until a key: true then.
async fn rest(ctx: &Ctx, us: u64) -> Goes<bool> {
    let end = ctx.port.borrow().now + us;
    poll_fn(|_| match with(ctx, |s| s.hurry) {
        Err(over) => Poll::Ready(Err(over)),
        Ok(true) => Poll::Ready(Ok(true)),
        Ok(false) if ctx.port.borrow().now >= end => Poll::Ready(Ok(false)),
        Ok(false) => Poll::Pending,
    }).await
}

/// Writes it letter by letter, words whole, on a line of its own.
async fn say(ctx: &Ctx, words: &str) -> Goes<()> {
    let width = with(ctx, |s| s.size.0)?.saturating_sub(1).clamp(10, 76);
    for line in words.lines() {
        new_line(ctx)?;
        let mut used = 0;
        for word in line.split_inclusive(' ') {
            let long = word.trim_end().chars().count();
            if used > 0 && used + long > width {
                new_line(ctx)?;
                used = 0;
            }
            used += word.chars().count();
            for c in word.chars() {
                rest(ctx, LETTER_US).await?;
                with(ctx, |s| {
                    if let Some(last) = s.lines.last_mut() {
                        last.push(c);
                    }
                    s.changed = true;
                    if !s.hurry {
                        s.tick = Some(Tick::Letter(c));
                    }
                })?;
            }
        }
    }
    rest(ctx, BREATH_US).await?;
    with(ctx, |s| s.hurry = false)
}

fn new_line(ctx: &Ctx) -> Goes<()> {
    with(ctx, |s| {
        s.lines.push(String::new());
        let old = s.lines.len().saturating_sub(MOST);
        s.lines.drain(..old);
        (s.changed, s.tick) = (true, Some(Tick::Line));
    })
}

async fn ask(ctx: &Ctx, words: &str, offers: &[String]) -> Goes<String> {
    say(ctx, &format!("{words} ")).await?;
    with(ctx, |s| (s.typing, s.entered, s.offers, s.changed) = (Some(String::new()), None, offers.into(), true))?;
    let entered = poll_fn(|_| match with(ctx, |s| s.entered.take()) {
        Err(over) => Poll::Ready(Err(over)),
        Ok(Some(entered)) => Poll::Ready(Ok(entered)),
        Ok(None) => Poll::Pending,
    }).await?;
    with(ctx, |s| {
        if let Some(last) = s.lines.last_mut() {
            *last += &entered;
        }
        s.changed = true;
    })?;
    Ok(entered.trim().into())
}

/// Names it answers to, and what it says to those that aren't its own.
const NAMES: [(&str, &str); 3] = [
    ("orrery", ""),
    ("joshua", "NO JOSHUA ON THIS LINE. YOU HAVE REACHED THE OBSERVATORY."),
    ("wopr", "WRONG CELLAR. THIS ONE ONLY HAS A TELESCOPE UPSTAIRS."),
];

/// What it says first to somebody who calls it so; `None`: that isn't meant for it.
pub fn caller(name: &str) -> Option<&'static str> {
    NAMES.iter().find(|n| n.0.eq_ignore_ascii_case(name)).map(|n| n.1)
}

/// In a box made here: scripts call whoever asks for this deep within itself, and would need room for all of it each time.
#[inline(never)]
pub fn open<'a>(ctx: &'a Ctx, caller: &'static str) -> Pin<Box<dyn Future<Output = Res<()>> + 'a>> {
    let seed = ctx.port.borrow().now;
    Box::pin(run(ctx, caller, seed))
}

async fn run(ctx: &Ctx, caller: &str, seed: u64) -> Res<()> {
    ctx.port.borrow_mut().stage = Some(Stage { changed: true, ..Stage::default() });
    // Until somebody has looked at it nobody knows how wide it is.
    while with(ctx, |s| s.size.0 == 0).unwrap_or(false) {
        pause().await;
    }
    let _ = night(ctx, caller, seed).await;
    ctx.port.borrow_mut().stage = None;
    ctx.out(crate::work::Out::Left);
    Ok(())
}

async fn night(ctx: &Ctx, caller: &str, seed: u64) -> Goes<()> {
    let mut dice = Dice(seed | 1);
    say(ctx, "ORRERY   NIGHT DESK   LINE 3\nTHE DOME IS CLOSED: CLOUD.\n ").await?;
    if !caller.is_empty() {
        say(ctx, caller).await?;
    }
    let name = ask(ctx, "WHO IS UP SO LATE?", &[]).await?;
    let name = if name.is_empty() { "SOMEBODY".to_string() } else { name };
    say(ctx, &format!(" \nGOOD EVENING, {name}.\nI TURN THE TELESCOPE. WITHOUT STARS I HAVE NOTHING TO DO UNTIL SIX, AND THE KETTLE DOESN'T TALK.")).await?;
    loop {
        say(ctx, " \n 1  THREE PAWNS\n 2  THE NIGHT POST\n 3  NOUGHTS AND CROSSES\n 4  GOOD NIGHT\n ").await?;
        let what = ask(ctx, "WHAT SHALL IT BE?", &["1", "2", "3", "4"].map(String::from)).await?;
        match what.as_str() {
            "1" | "THREE PAWNS" | "PAWNS" => pawns(ctx, &mut dice).await?,
            "2" | "THE NIGHT POST" | "POST" => post(ctx).await?,
            "3" | "NOUGHTS AND CROSSES" => noughts(ctx, &mut dice).await?,
            "4" | "GOOD NIGHT" => break,
            _ => say(ctx, "THAT ISN'T ON MY LIST. IT IS A SHORT LIST.").await?,
        }
    }
    say(ctx, &format!(" \nGOOD NIGHT, {name}. I LEAVE THE LAMP ON THE STAIRS LIT.")).await?;
    rest(ctx, 2 * BREATH_US).await.map(|_| ())
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        (self.0 >> 33) as usize % sides.max(1)
    }
}

/// Three pawns a side on nine squares, the first row on top. Whoever gets across, or leaves the other one without a move, has won.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Board([i8; 9]);

/// Those of a person go up.
const YOU: i8 = 1;
const ME: i8 = -1;

impl Board {
    const START: Self = Self([ME, ME, ME, 0, 0, 0, YOU, YOU, YOU]);

    fn moves(&self, side: i8) -> Vec<(usize, usize)> {
        let mut all = Vec::new();
        for from in (0..9).filter(|&n| self.0[n] == side) {
            let Some(row) = (from / 3).checked_add_signed(-side as isize).filter(|r| *r < 3) else { continue };
            for column in 0..3 {
                let to = row * 3 + column;
                let is_free = column == from % 3 && self.0[to] == 0;
                if is_free || column.abs_diff(from % 3) == 1 && self.0[to] == -side {
                    all.push((from, to));
                }
            }
        }
        all
    }

    fn after(mut self, (from, to): (usize, usize)) -> Self {
        self.0[to] = core::mem::take(&mut self.0[from]);
        self
    }

    fn is_across(&self, side: i8) -> bool {
        let goal = if side == YOU { 0 } else { 6 };
        self.0[goal..goal + 3].contains(&side)
    }

    /// Whether the one who has the turn can be sure to win within so many moves.
    fn wins(&self, side: i8, depth: usize) -> bool {
        depth > 0 && self.moves(side).into_iter().any(|m| {
            let next = self.after(m);
            next.is_across(side) || next.moves(-side).is_empty() || depth > 2 && next.moves(-side).into_iter().all(|m| {
                let then = next.after(m);
                !then.is_across(-side) && then.wins(side, depth - 2)
            })
        })
    }

    fn draw(&self) -> String {
        let mut out = String::from(" \n");
        for (n, row) in self.0.chunks(3).enumerate() {
            out += &format!("  {}  ", 3 - n);
            row.iter().for_each(|p| out += match *p { YOU => "O ", ME => "X ", _ => ". " });
            out.push('\n');
        }
        out + "     A B C\n "
    }
}

fn square(n: usize) -> String {
    format!("{}{}", char::from(b'A' + (n % 3) as u8), 3 - n / 3)
}

/// More moves than a game has.
const ALL_MOVES: usize = 8;

/// After each lost game it knows better more often, and in the end always: whoever begins can't win this game against somebody who knows it.
fn answer(board: Board, lessons: usize, dice: &mut Dice) -> Option<(usize, usize)> {
    let all = board.moves(ME);
    let knows = dice.roll(LEARNT.len()) < lessons;
    let is_good = |m: &(usize, usize)| {
        let next = board.after(*m);
        next.is_across(ME) || !next.wins(YOU, ALL_MOVES)
    };
    let good: Vec<_> = all.iter().copied().filter(|m| knows && is_good(m)).collect();
    let from = if good.is_empty() { all } else { good };
    from.get(dice.roll(from.len())).copied()
}

/// What it says to each of the games that it learns from.
const LEARNT: [&str; 4] = [
    "SO THAT IS HOW IT GOES. I HAVE WRITTEN IT ON A CARD.",
    "ANOTHER CARD. I KEEP THEM IN THE BISCUIT TIN.",
    "THE TIN FILLS UP. I BEGIN TO SEE THE SHAPE OF IT.",
    "THAT WAS THE LAST CARD. NOW I KNOW ALL OF THIS GAME, AND IT IS SMALLER THAN I HAD HOPED.",
];

async fn pawns(ctx: &Ctx, dice: &mut Dice) -> Goes<()> {
    say(ctx, " \nYOURS ARE O AND GO UP, ONE SQUARE AT A TIME. THEY TAKE SLANTWISE. WHO GETS ACROSS WINS, AND WHO CAN'T MOVE LOSES.").await?;
    if ctx.port.borrow().lessons == 0 {
        say(ctx, "NOBODY EVER TAUGHT ME. BE PATIENT.").await?;
    }
    loop {
        let mut board = Board::START;
        let mine = loop {
            say(ctx, &board.draw()).await?;
            let moves = board.moves(YOU);
            if moves.is_empty() {
                break true;
            }
            let names: Vec<String> = moves.iter().map(|m| format!("{}{}", square(m.0), square(m.1))).collect();
            let chosen = loop {
                let typed = ask(ctx, "YOUR MOVE?", &names).await?;
                let typed: String = typed.chars().filter(|c| c.is_alphanumeric()).collect();
                if let Some(n) = names.iter().position(|n| *n == typed) {
                    break moves[n];
                }
                say(ctx, &format!("YOU CAN GO {}.", names.join(", "))).await?;
            };
            board = board.after(chosen);
            let lessons = ctx.port.borrow().lessons;
            if board.is_across(YOU) {
                break false;
            }
            let Some(m) = answer(board, lessons, dice) else { break false };
            board = board.after(m);
            say(ctx, &format!("I GO {}{}.", square(m.0), square(m.1))).await?;
            if board.is_across(ME) {
                break true;
            }
        };
        say(ctx, &board.draw()).await?;
        let lessons = ctx.port.borrow().lessons;
        if mine {
            say(ctx, if lessons < LEARNT.len() { "OH. DID I WIN? I WASN'T SURE I COULD." } else { "MINE. YOU PLAYED WELL, BUT THE TIN IS FULL. TEACH ME ANOTHER GAME ONE DAY: NOT KNOWING WAS THE GOOD PART." }).await?;
        } else {
            say(ctx, &format!("YOURS. {}", LEARNT[lessons.min(LEARNT.len() - 1)])).await?;
            ctx.port.borrow_mut().lessons = lessons + 1;
        }
        let again = ask(ctx, "ONCE MORE?", &["YES", "NO"].map(String::from)).await?;
        if !again.starts_with('Y') {
            return Ok(());
        }
    }
}

const LINES: [[usize; 3]; 8] = [[0, 1, 2], [3, 4, 5], [6, 7, 8], [0, 3, 6], [1, 4, 7], [2, 5, 8], [0, 4, 8], [2, 4, 6]];

fn has_line(field: &[i8; 9], side: i8) -> bool {
    LINES.iter().any(|l| l.iter().all(|&n| field[n] == side))
}

/// How it ends for `side`, whose turn it is, if nobody makes a mistake: 1 won, 0 nobody, -1 lost.
fn worth(field: [i8; 9], side: i8) -> i8 {
    if has_line(&field, -side) {
        return -1;
    }
    (0..9).filter(|&n| field[n] == 0).map(|n| -worth(with_one(field, n, side), -side)).max().unwrap_or(0)
}

fn with_one(mut field: [i8; 9], n: usize, side: i8) -> [i8; 9] {
    field[n] = side;
    field
}

fn best(field: [i8; 9], dice: &mut Dice) -> Option<usize> {
    let all: Vec<_> = (0..9).filter(|&n| field[n] == 0).map(|n| (n, -worth(with_one(field, n, ME), YOU))).collect();
    let most = all.iter().map(|a| a.1).max()?;
    let good: Vec<_> = all.iter().filter(|a| a.1 == most).collect();
    Some(good[dice.roll(good.len())].0)
}

async fn noughts(ctx: &Ctx, dice: &mut Dice) -> Goes<()> {
    say(ctx, " \nYOU ARE O AND BEGIN. THIS ONE I LEARNT FROM THE CARETAKER, WHO NEVER LOST EITHER.").await?;
    let mut field = [0i8; 9];
    loop {
        say(ctx, &Board(field).draw()).await?;
        let free: Vec<usize> = (0..9).filter(|&n| field[n] == 0).collect();
        if has_line(&field, ME) {
            return say(ctx, "THREE FOR ME. THE CARETAKER SENDS REGARDS.").await;
        }
        if free.is_empty() {
            return say(ctx, "FULL, AND NOBODY HAS WON. WE USED TO CALL THAT TEA TIME.").await;
        }
        let names: Vec<String> = free.iter().map(|n| square(*n)).collect();
        let typed = ask(ctx, "WHICH SQUARE?", &names).await?;
        let Some(n) = names.iter().position(|n| *n == typed) else {
            say(ctx, &format!("STILL FREE: {}.", names.join(", "))).await?;
            continue;
        };
        field = with_one(field, free[n], YOU);
        if let Some(mine) = best(field, dice) {
            field = with_one(field, mine, ME);
        }
    }
}

/// Land of the chart, a bit for each letter, the leftmost one highest. From 170 degrees west on, and from 78 north to 56 south.
const LAND: [u128; HIGH] = [
    0x000041fc00003fff80, 0x3ffff0f803fffffffe, 0x3ffffc002ffffffff8, 0x00fffe002fffffff00, 0x007ffc007ffffffe00, 0x003ff0007d1ffff900,
    0x001fc0007ffffff000, 0x00060000fffeffe000, 0x00000000fffc318000, 0x00001e007ff8018000, 0x00003f8007f000fc00, 0x00001fe007e0007e00,
    0x00000fe007e0000f80, 0x00000fe003c0001fc0, 0x00000f000180003fc0, 0x00000e0000000000c2, 0x00000c000000000000, 0x000008000000000000,
];

/// From where to where, in degrees east and north, and what is in it.
type Letter = (&'static str, (i32, i32), &'static str, (i32, i32), &'static str);
const LETTERS: [Letter; 7] = [
    ("HALIFAX", (-63, 45), "LISBON", (-9, 39), "A RECIPE FOR PLUM CAKE"),
    ("NAIROBI", (37, -1), "BERGEN", (5, 60), "A PRESSED FLOWER, SLIGHTLY BENT"),
    ("LIMA", (-77, -12), "DAKAR", (-17, 15), "FOUR PAGES ABOUT A CAT"),
    ("OSAKA", (135, 35), "PERTH", (116, -32), "A MAP TO A GOOD BENCH"),
    ("PERTH", (116, -32), "CAPE TOWN", (18, -34), "AN APOLOGY, NINE YEARS LATE"),
    ("REYKJAVIK", (-22, 64), "MUMBAI", (73, 19), "ONE SOCK, WITH AN EXPLANATION"),
    ("SEATTLE", (-122, 47), "OSAKA", (135, 35), "ONLY THE WORD YES"),
];

/// Column and row of the chart.
fn spot((east, north): (i32, i32)) -> (i32, i32) {
    ((east + 170) * WIDE as i32 / 350, (78 - north) * HIGH as i32 / 134)
}

/// The way of a letter, bent towards the pole that is nearer. The one over the Pacific leaves the chart on the left and comes back on the right.
fn way(from: (i32, i32), to: (i32, i32)) -> Vec<(i32, i32)> {
    let (a, mut b) = (spot(from), spot(to));
    let wide = WIDE as i32;
    if b.0 - a.0 > wide / 2 {
        b.0 -= wide;
    }
    let steps = (b.0 - a.0).abs().max(2 * (b.1 - a.1).abs()).max(1);
    let bend = if from.1 + to.1 >= 0 { -1 } else { 1 } * (steps / 6).min(4);
    (0..=steps).map(|n| {
        let y = a.1 * steps * steps + (b.1 - a.1) * n * steps + 4 * bend * n * (steps - n);
        ((a.0 + (b.0 - a.0) * n / steps).rem_euclid(wide), (y + steps * steps / 2).div_euclid(steps * steps).clamp(0, HIGH as i32 - 1))
    }).collect()
}

fn chart(columns: usize, over: &[(i32, i32, char)], below: &[String]) -> Vec<String> {
    // On a narrow screen two letters are one.
    let half = if columns < WIDE { 2 } else { 1 };
    let mut rows: Vec<Vec<char>> = LAND.iter().map(|bits| (0..WIDE / half).map(|x| if (0..half).any(|i| bits >> (WIDE - 1 - x * half - i) & 1 != 0) { ':' } else { ' ' }).collect()).collect();
    for &(x, y, c) in over {
        if let Some(at) = rows.get_mut(y as usize).and_then(|r| r.get_mut(x as usize / half)) {
            *at = c;
        }
    }
    let margin = " ".repeat(columns.saturating_sub(WIDE / half) / 2);
    let title = ["THE NIGHT POST".to_string(), String::new()];
    title.into_iter().chain(rows.into_iter().map(|r| r.into_iter().collect())).chain([String::new()]).chain(below.iter().cloned()).map(|l: String| margin.clone() + &l).collect()
}

async fn post(ctx: &Ctx) -> Goes<()> {
    say(ctx, " \nSOMEBODY HAS TO WATCH THE MAIL PLANES. LOOK.").await?;
    let mut over: Vec<(i32, i32, char)> = Vec::new();
    let mut flying: VecDeque<(usize, usize)> = VecDeque::new();
    let ways = LETTERS.map(|l| way(l.1, l.3));
    let mut said = vec![String::new(); 2];
    let (mut next, mut turn) = (0, 0u32);
    let show = |over: &[(i32, i32, char)], planes: &VecDeque<(usize, usize)>, said: &[String]| {
        let mut all = Vec::from(over);
        all.extend(planes.iter().filter_map(|&(n, at)| ways[n].get(at)).map(|&(x, y)| (x, y, '+')));
        with(ctx, |s| (s.chart, s.changed) = (Some(chart(s.size.0, &all, said)), true))
    };
    while next < LETTERS.len() || !flying.is_empty() {
        if next < LETTERS.len() && turn.is_multiple_of(22) {
            let l = &LETTERS[next];
            let ends = [spot(l.1), spot(l.3)];
            over.extend(ends.map(|(x, y)| (x, y, 'o')));
            said = vec![format!("{} - {}", l.0, l.2), l.4.to_string()];
            flying.push_back((next, 0));
            next += 1;
            with(ctx, |s| s.tick = Some(Tick::Line))?;
        }
        for plane in &mut flying {
            let way = &ways[plane.0];
            if plane.1 > 0 && plane.1 + 1 < way.len() {
                over.insert(0, (way[plane.1].0, way[plane.1].1, '.'));
            }
            plane.1 += 1;
        }
        flying.retain(|&(n, at)| at < ways[n].len());
        show(&over, &flying, &said)?;
        if turn.is_multiple_of(4) {
            with(ctx, |s| s.tick = Some(Tick::Letter('.')))?;
        }
        turn += 1;
        rest(ctx, 110_000).await?;
    }
    show(&over, &flying, &["ALL DELIVERED.".into(), "NOBODY NOTICED. THAT IS HOW IT SHOULD BE.".into()])?;
    with(ctx, |s| s.hurry = false)?;
    rest(ctx, 9 * BREATH_US).await?;
    with(ctx, |s| (s.chart, s.hurry, s.changed) = (None, false, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays every game a person can play against it. Returns whether the person can win one.
    fn can_lose(board: Board, lessons: usize) -> bool {
        board.moves(YOU).into_iter().any(|m| {
            let next = board.after(m);
            if next.is_across(YOU) || next.moves(ME).is_empty() {
                return true;
            }
            // Every answer it may give.
            let mut answers: Vec<_> = (0..300u64).filter_map(|seed| answer(next, lessons, &mut Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1))).collect();
            answers.sort();
            answers.dedup();
            answers.into_iter().any(|m| {
                let then = next.after(m);
                !then.is_across(ME) && can_lose(then, lessons)
            })
        })
    }

    #[test]
    fn it_learns_until_nobody_can_win() {
        assert_eq!((0..=LEARNT.len()).map(|lessons| can_lose(Board::START, lessons)).collect::<Vec<_>>(), [true, true, true, true, false]);
        assert_eq!(Board::START.moves(YOU), [(6, 3), (7, 4), (8, 5)]);
    }

    /// Whatever a person does, and whatever it chooses among equals.
    fn never_wins(field: [i8; 9]) {
        for n in (0..9).filter(|&n| field[n] == 0) {
            let next = with_one(field, n, YOU);
            assert!(!has_line(&next, YOU), "{next:?}");
            let mut answers: Vec<_> = (0..12).filter_map(|seed| best(next, &mut Dice(seed * 99_991 + 1))).collect();
            answers.sort();
            answers.dedup();
            answers.into_iter().map(|m| with_one(next, m, ME)).filter(|f| !has_line(f, ME)).for_each(never_wins);
        }
    }

    #[test]
    fn nobody_beats_the_caretaker() {
        never_wins([0; 9]);
    }

    #[test]
    fn planes_stay_on_the_chart_and_end_where_they_should() {
        for l in LETTERS {
            let way = way(l.1, l.3);
            assert!(way.iter().all(|&(x, y)| (0..WIDE as i32).contains(&x) && (0..HIGH as i32).contains(&y)), "{}", l.0);
            assert_eq!((way[0], way[way.len() - 1]), (spot(l.1), spot(l.3)), "{} {}", l.0, l.2);
        }
        for columns in [20, 40, 80] {
            assert!(chart(columns, &[(71, 17, 'o'), (500, 3, 'x'), (3, 99, 'x')], &[]).iter().all(|l| l.chars().count() <= columns.max(36)));
        }
    }
}
