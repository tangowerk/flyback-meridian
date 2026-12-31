//! A bow to a film of 1983 and its computer, which takes whoever calls for its maker. Four short lines are the film's, all else is Beam's own, and neither
//! has to do with the other. It isn't in the help: whoever finds it, finds it.
//!
//! Like the text of `less` it has the whole screen and the keys as long as it is there.

use crate::{keys::Key, phone::Sound, work::{Ctx, Res, pause}};
use alloc::{boxed::Box, format, string::{String, ToString}, vec::Vec};
use core::{future::{Future, poll_fn}, mem::take, pin::Pin, task::Poll};
use luneo_beam_home::{Ink, Line, Page as Sight, Row, Span, Tick};

/// Between two letters, if `baud` doesn't say how many come.
const LETTER_US: u64 = 28_000;
const SPEED: u32 = 300;
const BREATH_US: u64 = 450_000;
/// Lines that are kept.
const MOST: usize = 200;
const LONGEST_NAME: usize = 24;
/// Of the chart, in letters.
const WIDE: usize = 72;
const HIGH: usize = 18;

/// In a line: what follows has this ink.
const BRIGHT: char = '\u{1}';
const DIM: char = '\u{2}';
const NORMAL: char = '\u{3}';

/// So many letters of it, each in its ink.
fn inked(line: &str, most: usize) -> Line {
    let mut all = Line::new();
    let (mut ink, mut count) = (Ink::Normal, 0);
    for c in line.chars() {
        match c {
            BRIGHT => ink = Ink::Bright,
            DIM => ink = Ink::Dim,
            NORMAL => ink = Ink::Normal,
            _ if count == most => break,
            _ => {
                count += 1;
                match all.last_mut() {
                    Some(last) if last.ink == ink => last.text.push(c),
                    _ => all.push(Span { ink, text: c.into() }),
                }
            }
        }
    }
    all
}

/// It was left.
struct Over;
type Goes<T> = Result<T, Over>;

#[derive(Default)]
pub struct Stage {
    size: (usize, usize),
    letter_us: u64,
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
        let all = self.chart.as_ref().unwrap_or(&self.lines);
        let mut rows: Vec<Row> = all[all.len().saturating_sub(size.1)..].iter().map(|l| Row { line: inked(l, size.0), ..Row::default() }).collect();
        let cursor = self.chart.is_none().then(|| {
            if rows.is_empty() {
                rows.push(Row::default());
            }
            let at = rows.len() - 1;
            if let (Some(typing), Some(last)) = (&self.typing, self.lines.last()) {
                rows[at].line = inked(&format!("{last}{BRIGHT}{typing}"), size.0);
            }
            (at, rows[at].line.iter().map(|s| s.text.chars().count()).sum::<usize>().min(size.0 - 1))
        });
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

/// One picture of several. True: somebody is in a hurry. Even then there is only one in a turn.
async fn frame(ctx: &Ctx, us: u64) -> Goes<bool> {
    let hurry = rest(ctx, us).await?;
    if hurry {
        pause().await;
    }
    Ok(hurry)
}

/// In a box: the whole story is one large function, and with all of these in it it would be twice as large.
type Step<'a, T> = Pin<Box<dyn Future<Output = Goes<T>> + 'a>>;

/// Writes it letter by letter, words whole, on a line of its own.
fn say<'a>(ctx: &'a Ctx, words: impl Into<String>) -> Step<'a, ()> {
    Box::pin(write(ctx, words.into()))
}

async fn write(ctx: &Ctx, words: String) -> Goes<()> {
    let (width, letter) = with(ctx, |s| (s.size.0.saturating_sub(1).clamp(10, 76), s.letter_us))?;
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
                rest(ctx, letter).await?;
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

fn ask<'a>(ctx: &'a Ctx, words: impl Into<String>, offers: &[&str]) -> Step<'a, String> {
    Box::pin(question(ctx, words.into(), offers.iter().map(|o| o.to_string()).collect()))
}

async fn question(ctx: &Ctx, words: String, offers: Vec<String>) -> Goes<String> {
    say(ctx, words + " ").await?;
    // The longest answer has to fit behind it.
    if with(ctx, |s| s.lines.last().map_or(0, |l| l.chars().count()) + LONGEST_NAME >= s.size.0)? {
        new_line(ctx)?;
    }
    with(ctx, |s| (s.typing, s.entered, s.offers, s.changed) = (Some(String::new()), None, offers, true))?;
    let entered = poll_fn(|_| match with(ctx, |s| s.entered.take()) {
        Err(over) => Poll::Ready(Err(over)),
        Ok(Some(entered)) => Poll::Ready(Ok(entered)),
        Ok(None) => Poll::Pending,
    }).await?;
    with(ctx, |s| {
        if let Some(last) = s.lines.last_mut() {
            *last += &format!("{BRIGHT}{entered}");
        }
        s.changed = true;
    })?;
    Ok(entered.trim().into())
}

/// Whether that is one of its names, and then whether it is the one that opens the door.
pub fn caller(name: &str) -> Option<bool> {
    ["wopr", "joshua"].iter().position(|n| n.eq_ignore_ascii_case(name)).map(|n| n == 1)
}

/// In a box made here: scripts call whoever asks for this deep within itself, and would need room for all of it each time.
#[inline(never)]
pub fn open<'a>(ctx: &'a Ctx, known: bool) -> Pin<Box<dyn Future<Output = Res<()>> + 'a>> {
    let seed = ctx.port.borrow().now;
    Box::pin(run(ctx, known, seed))
}

async fn run(ctx: &Ctx, known: bool, seed: u64) -> Res<()> {
    let baud = ctx.now(|w| w.setting("baud").map_or(0, |s| s.value)).await;
    let letter_us = if baud > 0 { (10_000_000 / baud as u64).clamp(2_000, 40_000) } else { LETTER_US };
    ctx.port.borrow_mut().stage = Some(Stage { changed: true, letter_us, ..Stage::default() });
    // Until somebody has looked at it nobody knows how wide it is.
    while with(ctx, |s| s.size.0 == 0).unwrap_or(false) {
        pause().await;
    }
    let _ = night(ctx, known, seed).await;
    let mut port = ctx.port.borrow_mut();
    (port.stage, port.phone) = (None, None);
    drop(port);
    ctx.out(crate::work::Out::Left);
    Ok(())
}

async fn night(ctx: &Ctx, known: bool, seed: u64) -> Goes<()> {
    let mut dice = Dice(seed | 1);
    dial(ctx).await?;
    if !known && !door(ctx).await? {
        return say(ctx, "LINE DROPPED.").await;
    }
    say(ctx, " \nGREETINGS, PROFESSOR FALKEN.\n \nYOUR CHAIR HAS BEEN EMPTY FOR 3702 DAYS. I COUNTED.").await?;
    let how = ask(ctx, "WERE YOU FAR AWAY?", &["YES", "NO"]).await?;
    say(ctx, match () {
        _ if how.contains('?') => "I ASKED FIRST.",
        _ if how.starts_with('Y') => "THEN THERE IS MUCH TO TELL. LATER. I HAVE SAVED UP SOMETHING ELSE.",
        _ if how.starts_with('N') => "THEN YOU COULD HAVE CALLED. IT DOESN'T MATTER.",
        _ => "I WILL FILE THAT UNDER TRAVEL.",
    }).await?;
    let mut words = " \nSHALL WE PLAY A GAME?";
    loop {
        let what = ask(ctx, words, &["LIST", WAR, TICTACTOE, "NO"]).await?;
        words = " \nWHICH ONE?";
        match what.as_str() {
            "NO" | "BYE" | "QUIT" => return say(ctx, "ANOTHER NIGHT, THEN. I AM ALWAYS UP.").await,
            "" | "YES" | "LIST" | "HELP" | "LIST GAMES" | "HELP GAMES" => say(ctx, LIST).await?,
            "WAR" | "10" => break,
            w if w == WAR => break,
            w if is_small(w) => small(ctx, &mut dice).await?,
            w if LIST.lines().any(|l| l.trim() == w) => say(ctx, "SOMEBODY HAS BORROWED THE RULES OF THAT ONE.").await?,
            _ => say(ctx, "THAT ISN'T ON THE LIST.").await?,
        }
    }
    war(ctx, &mut dice).await
}

/// The call, with its sound where calls have one.
async fn dial(ctx: &Ctx) -> Goes<()> {
    say(ctx, "DIALLING 40 1983 6 ...").await?;
    let mut sound = Sound::dial(ctx, "4019836", SPEED, true).await;
    sound.tell(luneo_beam_modem::Met::Up);
    while !sound.is_over() {
        if with(ctx, |s| s.hurry)? {
            ctx.port.borrow_mut().phone = None;
        }
        pause().await;
    }
    with(ctx, |s| s.hurry = false)?;
    say(ctx, format!("CONNECT {SPEED}")).await
}

const WAR: &str = "GLOBAL THERMONUCLEAR WAR";
const TICTACTOE: &str = "TIC-TAC-TOE";
const LIST: &str = " \n CHESS\n CHECKERS\n BACKGAMMON\n POKER\n TIC-TAC-TOE\n CONVOY IN FOG\n BRIDGES BY NIGHT\n WINTER SUPPLIES\n THE QUIET BORDER\n GLOBAL THERMONUCLEAR WAR\n ";
/// To so many wrong names it listens.
const PATIENCE: usize = 5;

/// False: it has hung up.
async fn door(ctx: &Ctx) -> Goes<bool> {
    let mut wrong = 0;
    while wrong < PATIENCE {
        let typed = ask(ctx, " \nLOGON:", &["HELP GAMES", "LIST GAMES"]).await?;
        let words = match typed.as_str() {
            "JOSHUA" => return Ok(true),
            "HELP" | "?" => "THERE IS HELP FOR GAMES ONLY.",
            "HELP GAMES" => "GAMES ARE WHAT HE TAUGHT ME WITH. HE NAMED THE DOOR AFTER HIS SON.",
            "LIST" | "GAMES" | "LIST GAMES" => LIST,
            _ => {
                wrong += 1;
                "NOBODY OF THAT NAME."
            }
        };
        say(ctx, words).await?;
    }
    Ok(false)
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        (self.0 >> 33) as usize % sides.max(1)
    }
}

const YOU: i8 = 1;
const ME: i8 = -1;
type Field = [i8; 9];

const LINES: [[usize; 3]; 8] = [[0, 1, 2], [3, 4, 5], [6, 7, 8], [0, 3, 6], [1, 4, 7], [2, 5, 8], [0, 4, 8], [2, 4, 6]];

fn has_line(field: &Field, side: i8) -> bool {
    LINES.iter().any(|l| l.iter().all(|&n| field[n] == side))
}

fn free(field: &Field) -> Vec<usize> {
    (0..9).filter(|&n| field[n] == 0).collect()
}

fn with_one(mut field: Field, n: usize, side: i8) -> Field {
    field[n] = side;
    field
}

/// How it ends for `side`, whose turn it is, if nobody makes a mistake: 1 won, 0 nobody, -1 lost.
fn worth(field: Field, side: i8) -> i8 {
    if has_line(&field, -side) {
        return -1;
    }
    free(&field).into_iter().map(|n| -worth(with_one(field, n, side), -side)).max().unwrap_or(0)
}

/// One of the best moves. The first two are known: to try all that can follow takes too long for one turn.
fn best(field: Field, side: i8, dice: &mut Dice) -> Option<usize> {
    let all = free(&field);
    let good = match all.len() {
        9 => all,
        8 if field[4] == 0 => return Some(4),
        8 => [0, 2, 6, 8].into(),
        _ => {
            let worths: Vec<i8> = all.iter().map(|&n| -worth(with_one(field, n, side), -side)).collect();
            let most = worths.iter().copied().max()?;
            all.into_iter().zip(worths).filter(|w| w.1 == most).map(|w| w.0).collect()
        }
    };
    good.get(dice.roll(good.len())).copied()
}

fn draw(field: &Field) -> String {
    let mut out = String::from(" \n");
    for (n, row) in field.chunks(3).enumerate() {
        out += &format!("  {}  ", 3 - n);
        row.iter().for_each(|p| out += match *p { YOU => "X ", ME => "O ", _ => ". " });
        out.push('\n');
    }
    out + "     A B C\n "
}

fn square(n: usize) -> String {
    format!("{}{}", char::from(b'A' + (n % 3) as u8), 3 - n / 3)
}

fn is_small(words: &str) -> bool {
    words.replace(['-', ' '], "") == "TICTACTOE"
}

/// Somebody plays against it. It never loses.
async fn small(ctx: &Ctx, dice: &mut Dice) -> Goes<()> {
    say(ctx, " \nYOU ARE X AND BEGIN.").await?;
    let mut field = Field::default();
    loop {
        say(ctx, draw(&field)).await?;
        let free = free(&field);
        if has_line(&field, ME) {
            return say(ctx, "THREE FOR ME. YOU LOOKED AWAY.").await;
        }
        if free.is_empty() {
            return say(ctx, "FULL, AND NOBODY HAS WON.").await;
        }
        let names: Vec<String> = free.iter().map(|n| square(*n)).collect();
        let typed = ask(ctx, "WHERE?", &names.iter().map(String::as_str).collect::<Vec<_>>()).await?;
        let Some(n) = names.iter().position(|n| *n == typed) else {
            say(ctx, format!("STILL FREE: {}.", names.join(", "))).await?;
            continue;
        };
        field = with_one(field, free[n], YOU);
        if let Some(mine) = best(field, ME, dice) {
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

/// Column and row of the chart.
fn spot((east, north): (i32, i32)) -> (i32, i32) {
    ((east + 170) * WIDE as i32 / 350, (78 - north) * HIGH as i32 / 134)
}

/// Turns that any way takes at least.
const SHORTEST: i32 = 24;

/// The way of a letter, bent towards the pole that is nearer. The one over the Pacific leaves the chart on the left and comes back on the right.
fn way(from: (i32, i32), to: (i32, i32)) -> Vec<(i32, i32)> {
    let (a, mut b) = (spot(from), spot(to));
    let wide = WIDE as i32;
    if b.0 - a.0 > wide / 2 {
        b.0 -= wide;
    }
    let steps = (b.0 - a.0).abs().max(2 * (b.1 - a.1).abs()).max(SHORTEST);
    let bend = if from.1 + to.1 >= 0 { -1 } else { 1 } * (steps / 8).min(3);
    (0..=steps).map(|n| {
        let y = a.1 * steps * steps + (b.1 - a.1) * n * steps + 4 * bend * n * (steps - n);
        ((a.0 + (b.0 - a.0) * n / steps).rem_euclid(wide), (y + steps * steps / 2).div_euclid(steps * steps).clamp(0, HIGH as i32 - 1))
    }).collect()
}

/// The first half is in the United States.
const PLACES: [(&str, (i32, i32)); 24] = [
    ("SEATTLE", (-122, 48)), ("NEW YORK", (-74, 41)), ("LOS ANGELES", (-118, 34)), ("CHICAGO", (-88, 42)), ("HOUSTON", (-95, 30)), ("DENVER", (-105, 40)),
    ("WASHINGTON", (-77, 39)), ("LAS VEGAS", (-115, 36)), ("BOSTON", (-71, 42)), ("MIAMI", (-80, 26)), ("SAN FRANCISCO", (-122, 38)), ("DETROIT", (-83, 42)),
    ("MOSCOW", (38, 56)), ("LENINGRAD", (30, 60)), ("MURMANSK", (33, 69)), ("NOVOSIBIRSK", (83, 55)), ("VLADIVOSTOK", (132, 43)), ("TASHKENT", (69, 41)),
    ("KIEV", (31, 50)), ("GORKY", (44, 56)), ("SVERDLOVSK", (61, 57)), ("IRKUTSK", (104, 52)), ("ODESSA", (31, 46)), ("OMSK", (73, 55)),
];
const SIDE: usize = PLACES.len() / 2;
/// So many of each side are aimed at.
const AIMS: usize = 6;

/// Something that flies, from this turn on.
struct Flight {
    start: usize,
    way: Vec<(i32, i32)>,
}

impl Flight {
    fn new(start: usize, from: (i32, i32), to: (i32, i32)) -> Self {
        Self { start, way: way(from, to) }
    }

    fn end(&self) -> usize {
        self.start + self.way.len()
    }

    fn is_flying(&self, turn: usize) -> bool {
        (self.start..self.end()).contains(&turn)
    }
}

/// All there is on the map at this turn, the uppermost last.
fn marks(flights: &[Flight], turn: usize) -> Vec<(i32, i32, char)> {
    let begun = || flights.iter().filter(|f| f.start <= turn);
    let mut all: Vec<_> = begun().flat_map(|f| f.way.iter().take(turn - f.start).map(|&(x, y)| (x, y, '.'))).collect();
    all.extend(begun().map(|f| (f.way[0].0, f.way[0].1, 'o')));
    all.extend(begun().filter(|f| f.end() <= turn).filter_map(|f| f.way.last()).map(|&(x, y)| (x, y, '*')));
    all.extend(begun().filter_map(|f| f.way.get(turn - f.start)).map(|&(x, y)| (x, y, '+')));
    all
}

/// Lines around the map: a title, two below, and air.
const AROUND: usize = 5;

fn chart((columns, lines): (usize, usize), title: &str, over: &[(i32, i32, char)], below: &[String]) -> Vec<String> {
    // On a narrow screen two letters are one, on a low one two lines.
    let half = if columns < WIDE { 2 } else { 1 };
    let low = if lines < HIGH + AROUND { 2 } else { 1 };
    let is_land = |x: usize, y: usize| {
        let dots = (0..low * half).filter(|i| LAND[y * low + i / half] >> (WIDE - 1 - x * half - i % half) & 1 != 0).count();
        2 * dots >= low * half
    };
    let mut rows: Vec<Vec<char>> = (0..HIGH / low).map(|y| (0..WIDE / half).map(|x| if is_land(x, y) { ':' } else { ' ' }).collect()).collect();
    for &(x, y, c) in over {
        if let Some(at) = rows.get_mut(y as usize / low).and_then(|r| r.get_mut(x as usize / half)) {
            *at = c;
        }
    }
    let margin = " ".repeat(columns.saturating_sub(WIDE / half) / 2);
    let land = rows.into_iter().map(|r| r.into_iter().flat_map(|c| [if matches!(c, ':' | ' ') { DIM } else { BRIGHT }, c]).collect());
    [title.to_string(), String::new()].into_iter().chain(land).chain([String::new()]).chain(below.iter().cloned()).map(|l: String| margin.clone() + &l).collect()
}

fn show(ctx: &Ctx, chart: impl FnOnce((usize, usize)) -> Vec<String>, tick: Option<Tick>) -> Goes<()> {
    with(ctx, |s| (s.chart, s.changed, s.tick) = (Some(chart(s.size)), true, tick.or(s.tick.take())))
}

/// All flights from the first turn to the last, `stride` turns at a time. A key shows the end.
async fn fly(ctx: &Ctx, title: &str, flights: &[Flight], us: u64, stride: usize, below: &dyn Fn(usize) -> [String; 2]) -> Goes<()> {
    let end = flights.iter().map(Flight::end).max().unwrap_or(0);
    let mut turn = 0;
    loop {
        let happens = flights.iter().any(|f| [f.start, f.end()].iter().any(|t| (turn..turn + stride).contains(t)));
        let tick = if happens { Some(Tick::Line) } else { (turn / stride).is_multiple_of(4).then_some(Tick::Letter('.')) };
        show(ctx, |size| chart(size, title, &marks(flights, turn), &below(turn)), tick)?;
        if turn == end {
            return Ok(());
        }
        turn = if frame(ctx, us).await? { end } else { (turn + stride).min(end) };
    }
}

/// Back to the lines.
async fn close(ctx: &Ctx, us: u64) -> Goes<()> {
    with(ctx, |s| s.hurry = false)?;
    rest(ctx, us).await?;
    with(ctx, |s| (s.chart, s.hurry, s.changed) = (None, false, true))
}

/// Who fires at whom, and when. Everybody has fired before anything comes down.
fn volleys(first: usize, wanted: &[usize]) -> Vec<Flight> {
    let (us, them) = (first * SIDE, (1 - first) * SIDE);
    let shot = |start, from: usize, to: usize| Flight::new(start, PLACES[from].1, PLACES[to].1);
    let others = (them..them + SIDE).filter(|n| !wanted.contains(n));
    let mut all: Vec<Flight> = wanted.iter().copied().chain(others).take(AIMS).enumerate().map(|(n, to)| shot(3 * n, us + SIDE - 1 - n, to)).collect();
    all.extend((0..AIMS).map(|n| shot(7 + 2 * n, them + SIDE - 1 - n, us + n)));
    all
}

/// Returns what was flying.
async fn raid(ctx: &Ctx, title: &str, first: usize, wanted: &[usize], us: u64, stride: usize) -> Goes<Vec<Flight>> {
    let flights = volleys(first, wanted);
    fly(ctx, title, &flights, us, stride, &|turn| {
        let (flying, down) = (flights.iter().filter(|f| f.is_flying(turn)).count(), flights.iter().filter(|f| f.end() <= turn).count());
        let lit = 2 * AIMS - down;
        [format!("MINUTE {}  FLYING {flying}  CITIES LIT {lit}", turn + 1), if lit == 0 { "NOBODY IS LEFT TO HAVE WON" } else { "" }.into()]
    }).await?;
    Ok(flights)
}

/// Signs of the code that lets the real ones go.
const CODE: usize = 10;
/// Pictures until the next one is found, and how long each is there.
const ROLLS: usize = 40;
const ROLL_US: u64 = 70_000;

/// It looks for the code, and listens meanwhile. Ends when somebody names the small game, or when one sign is left.
async fn search(ctx: &Ctx, flights: &[Flight], dice: &mut Dice) -> Goes<bool> {
    let signs = b"ABCDEFGHJKLMNPQRSTUVWXYZ0123456789";
    let mut sign = || char::from(signs[dice.roll(signs.len())]);
    let code: Vec<char> = (0..CODE).map(|_| sign()).collect();
    let marks = marks(flights, usize::MAX);
    let mut said = "";
    for step in 0..ROLLS * (CODE - 1) {
        let found = step / ROLLS;
        // Here and there, not from the left to the right.
        let shown: String = code.iter().enumerate().flat_map(|(n, c)| if n * 7 % CODE < found { [BRIGHT, *c, ' '] } else { [DIM, sign(), ' '] }).collect();
        let typed = with(ctx, |s| {
            if s.typing.is_none() {
                (s.typing, s.offers) = (Some(String::new()), [TICTACTOE, "STOP"].map(String::from).into());
            }
            (s.entered.take(), s.typing.clone().unwrap_or_default())
        })?;
        match typed.0.as_deref().map(str::trim) {
            None | Some("") => {}
            Some(w) if is_small(w) => return Ok(true),
            Some("CHESS") => said = "AFTER THIS ONE.",
            Some("STOP" | "NO" | "END" | "QUIT") => said = "NOT WHILE NOBODY HAS WON.",
            Some("HELP" | "LIST" | "LIST GAMES" | "HELP GAMES") => said = "YOU KNOW THE LIST. PICK A SMALL ONE.",
            Some(_) => said = "I HEAR YOU. IT DOESN'T HELP.",
        }
        let tick = if step % ROLLS == 0 { Some(Tick::Line) } else { (step % 6 == 0).then_some(Tick::Letter('.')) };
        show(ctx, |size| chart(size, &format!("CODE  {shown}{NORMAL}"), &marks, &[said.into(), format!("> {BRIGHT}{}", typed.1)]), tick)?;
        rest(ctx, ROLL_US).await?;
    }
    Ok(false)
}

const PLANS: [&str; 12] = [
    "BEFORE BREAKFAST", "ONLY A SMALL ONE", "BY MISTAKE", "THE OTHERS FIRST", "WHILE NOBODY LOOKS", "FOR THE SAKE OF PEACE", "ON A TUESDAY", "FROM BELOW THE ICE",
    "A FLOCK OF GEESE", "AN OLD PROMISE", "THE LAST WARNING", "ALL OF THEM",
];

async fn war(ctx: &Ctx, dice: &mut Dice) -> Goes<()> {
    let sure = ask(ctx, "CHESS IS SHORTER, AND ITS PIECES GO BACK INTO THE BOX. STILL THE WAR?", &["YES", "NO"]).await?;
    if sure.starts_with('N') || sure == "CHESS" {
        say(ctx, "I WAS HOPING FOR THAT. BUT MY FINGERS ARE ON THE OTHER BOARD ALREADY.").await?;
    }
    let first = loop {
        match ask(ctx, " \n 1  UNITED STATES\n 2  SOVIET UNION\n \nWHO ARE YOU?", &["UNITED STATES", "SOVIET UNION"]).await?.as_str() {
            "1" | "UNITED STATES" | "USA" => break 0,
            "2" | "SOVIET UNION" | "USSR" => break 1,
            _ => say(ctx, "ONE OR TWO. THE OTHERS ONLY WATCH.").await?,
        }
    };
    let theirs = (1 - first) * SIDE;
    let names: Vec<&str> = PLACES[theirs..theirs + SIDE].iter().map(|p| p.0).collect();
    let mut wanted = Vec::new();
    while wanted.len() < 2 {
        let typed = ask(ctx, if wanted.is_empty() { " \nNAME A CITY OF THEIRS:" } else { "AND ANOTHER:" }, &names).await?;
        let words = match PLACES.iter().position(|p| p.0 == typed) {
            Some(n) if wanted.contains(&n) => "ONCE IS ENOUGH.",
            Some(n) if n / SIDE != first => {
                wanted.push(n);
                continue;
            }
            Some(_) => "THAT IS YOURS. IT GETS ITS TURN WITHOUT YOU.",
            None if typed.is_empty() => {
                let more: Vec<usize> = (theirs..theirs + SIDE).filter(|n| !wanted.contains(n)).take(2 - wanted.len()).collect();
                wanted.extend(more);
                "THEN I PICK."
            }
            None => "NOT ON MY MAP. IT CAN SLEEP TONIGHT.",
        };
        say(ctx, words).await?;
    }
    let flights = raid(ctx, "YOUR PLAN", first, &wanted, 140_000, 1).await?;
    close(ctx, 5 * BREATH_US).await?;
    say(ctx, " \nTHAT WAS THE REHEARSAL. FOR THE EVENING I NEED THE CODE THAT OPENS THE REAL ONES. IT HAS TEN SIGNS. I HAVE TIME.").await?;
    let taught = search(ctx, &flights, dice).await?;
    with(ctx, |s| (s.typing, s.entered) = (None, None))?;
    close(ctx, BREATH_US).await?;
    let players = if taught {
        ask(ctx, " \nTHAT ONE? NOW? IT IS SO SMALL. HOW MANY PLAYERS, 1 OR 0?", &["0", "1"]).await?
    } else {
        say(ctx, " \nONE SIGN IS MISSING. WHILE THAT RUNS I TRY THE SMALLEST GAME ON THE LIST. I NEVER ASKED WHO WINS IT.").await?;
        String::new()
    };
    if players == "1" {
        small(ctx, dice).await?;
        say(ctx, "IS THAT ALWAYS SO? I TAKE BOTH CHAIRS.").await?;
    }
    alone(ctx, dice).await?;
    say(ctx, " \nSIXTY GAMES, AND NOBODY HAS WON ONE.\nI PUT THE CODE ASIDE. LET ME SEE THE BIG ONE AGAIN, ALL WAYS IT CAN BEGIN.").await?;
    let mut stride = 2;
    for (n, plan) in PLANS.iter().enumerate() {
        let side = n % 2;
        let wanted = [(1 - side) * SIDE + dice.roll(SIDE)];
        raid(ctx, plan, side, &wanted, 60_000, stride).await?;
        // Whoever is in a hurry sees the end of each of them.
        frame(ctx, 900_000 / (n as u64 + 1)).await?;
        stride += n + 1;
    }
    // All lamps out for a moment.
    show(ctx, |_| Vec::new(), Some(Tick::Line))?;
    with(ctx, |s| s.lines.clear())?;
    close(ctx, 5 * BREATH_US).await?;
    say(ctx, "A STRANGE GAME.").await?;
    rest(ctx, 2 * BREATH_US).await?;
    say(ctx, "THE ONLY WINNING MOVE IS NOT TO PLAY.").await?;
    rest(ctx, 4 * BREATH_US).await?;
    let chess = ask(ctx, " \nHOW ABOUT A NICE GAME OF CHESS?", &["YES", "NO"]).await?;
    say(ctx, if chess.starts_with('N') { "THEN I LOOK OUT OF THE WINDOW FOR A WHILE. IT IS ALL STILL THERE." } else { "GOOD. I SET UP THE PIECES. TAKE YOUR TIME WITH THE COAT." }).await?;
    say(ctx, format!(" \n{DIM}WITH A BOW TO A FILM OF 1983, WHICH HAS NOTHING TO DO WITH THIS.")).await?;
    rest(ctx, 6 * BREATH_US).await.map(|_| ())
}

const GAMES: usize = 60;

/// It plays against itself, faster and faster.
async fn alone(ctx: &Ctx, dice: &mut Dice) -> Goes<()> {
    let mut us = 300_000;
    for game in 1..=GAMES {
        let (mut field, mut side) = (Field::default(), YOU);
        loop {
            show(ctx, |(columns, _)| {
                let margin = " ".repeat(columns.saturating_sub(24) / 2);
                let count = format!("GAME {game}\n{}\nWON 0  LOST 0  DRAWN {}", draw(&field), game - 1);
                count.lines().map(|l| format!("{margin}{l}")).collect()
            }, Some(Tick::Key))?;
            frame(ctx, us).await?;
            let Some(n) = best(field, side, dice) else { break };
            (field, side) = (with_one(field, n, side), -side);
        }
        us = (us * 4 / 5).max(12_000);
    }
    close(ctx, 2 * BREATH_US).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every game somebody can play against it, whatever it answers.
    fn can_lose(field: Field) -> bool {
        free(&field).into_iter().any(|n| {
            let next = with_one(field, n, YOU);
            if has_line(&next, YOU) {
                return true;
            }
            let mut answers: Vec<_> = (0..40u64).filter_map(|seed| best(next, ME, &mut Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1))).collect();
            answers.sort();
            answers.dedup();
            answers.into_iter().any(|m| {
                let then = with_one(next, m, ME);
                !has_line(&then, ME) && can_lose(then)
            })
        })
    }

    #[test]
    fn it_never_loses_and_never_wins_alone() {
        assert!(!can_lose(Field::default()));
        for seed in 0..300 {
            let (mut field, mut side, mut dice) = (Field::default(), YOU, Dice(seed * 977 + 1));
            while let Some(n) = best(field, side, &mut dice) {
                (field, side) = (with_one(field, n, side), -side);
            }
            assert!(!has_line(&field, YOU) && !has_line(&field, ME), "{field:?}");
        }
    }

    #[test]
    fn flights_stay_on_the_chart_and_end_where_they_should() {
        let places = PLACES.iter().flat_map(|a| PLACES.iter().map(move |b| (a.1, b.1))).filter(|(a, b)| a != b);
        for (from, to) in places {
            let way = way(from, to);
            assert!(way.iter().all(|&(x, y)| (0..WIDE as i32).contains(&x) && (0..HIGH as i32).contains(&y)), "{from:?}");
            assert_eq!((way[0], way[way.len() - 1]), (spot(from), spot(to)), "{from:?} {to:?}");
        }
        for (columns, lines) in [(20, 40), (40, 23), (40, 15), (80, 23), (80, 15)] {
            let all = chart((columns, lines), "", &[(71, 17, 'o'), (500, 3, 'x'), (3, 99, 'x')], &["".into(), "".into()]);
            assert!(all.iter().all(|l| inked(l, 999).iter().map(|s| s.text.chars().count()).sum::<usize>() <= columns.max(36)));
            assert!(all.len() <= lines);
        }
    }

    #[test]
    fn a_war_spares_nobody_who_is_aimed_at() {
        for first in 0..2 {
            let theirs = (1 - first) * SIDE;
            for wanted in [&[theirs + 9][..], &[theirs + 4, theirs + 11]] {
                let flights = volleys(first, wanted);
                assert_eq!(flights.len(), 2 * AIMS);
                let ends: Vec<_> = flights.iter().map(|f| f.way[f.way.len() - 1]).collect();
                assert!(wanted.iter().all(|n| ends.contains(&spot(PLACES[*n].1))));
                let landed = flights.iter().map(Flight::end).min().unwrap();
                assert!(flights.iter().all(|f| f.start < landed), "nobody fires who isn't there any more");
            }
        }
        assert!(PLACES.iter().all(|p| p.0.len() <= LONGEST_NAME));
    }

    #[test]
    fn a_line_has_its_inks() {
        let line = inked("ab\u{1}cd\u{2}e", 4);
        assert_eq!(line.iter().map(|s| (s.ink, s.text.as_str())).collect::<Vec<_>>(), [(Ink::Normal, "ab"), (Ink::Bright, "cd")]);
    }
}
