//! What runs through a pipe, and what stands in it. Each asks the one before it for more, so whoever has enough ends the whole line.

use crate::{
    path,
    safe::{Behind, Writer, is_far},
    text,
    work::{Ctx, Found, NULL, Out, Res, Tag, Target, Thing, pause, says},
};
use alloc::{boxed::Box, collections::VecDeque, format, rc::Rc, string::String, vec, vec::Vec};
use core::{cell::RefCell, future::{Future, poll_fn}, pin::Pin, task::Poll::{Pending, Ready}};
use luneo_beam_home::{Entry, Fault, Ink, Item, Kind, Line};

pub enum Batch {
    Bytes(Vec<u8>),
    Things(Vec<Thing>),
}

pub type Step<'a> = Pin<Box<dyn Future<Output = Res<Option<Batch>>> + 'a>>;

impl Batch {
    /// Bytes it needs, by and large.
    pub fn len(&self) -> usize {
        match self {
            Batch::Bytes(b) => b.len(),
            Batch::Things(t) => t.iter().map(Thing::len).sum(),
        }
    }

    /// As they get into a file.
    pub fn bytes(self) -> Vec<u8> {
        match self {
            Batch::Bytes(b) => b,
            Batch::Things(t) => t.iter().flat_map(|t| (t.text() + "\n").into_bytes()).collect(),
        }
    }
}

/// `None`: that was all. Whoever makes something of nothing lets the main loop have a turn for each batch.
pub trait Stream {
    fn next(&mut self) -> Step<'_>;

    /// Goes on at this byte, if it can.
    fn seek(&mut self, _: u64) -> bool {
        false
    }

    /// Goes on at this address, if its lines have some.
    fn address(&mut self, _: u64) -> bool {
        false
    }

    /// The next words may stand behind its last ones, on the same line.
    fn is_open(&self) -> bool {
        false
    }

    /// Somebody at the other end may take a while, and nothing is lost if `next` is given up and asked again.
    fn is_talk(&self) -> bool {
        false
    }
}

pub type Input = Box<dyn Stream>;

/// Bytes of text at a time: every one could be a line of its own.
const TEXT: usize = 4096;
/// Longer lines are cut.
pub const LONGEST: usize = 1000;
/// Microseconds after which words of a talk are shown though their line may go on.
const HALF_US: u64 = 200_000;
/// How often `tail -f` looks whether there is more.
const LOOK_US: u64 = 1_000_000;
/// Things at a time.
const SOME: usize = 256;
/// What `tail` and `sort` keep, in bytes.
const MOST_KEPT: usize = 3 << 20;
const MOST_TO_SORT: usize = 10_000;

/// What is known at once.
pub struct Fixed(pub VecDeque<Thing>);

impl Fixed {
    pub fn of(things: impl IntoIterator<Item = Thing>) -> Input {
        Box::new(Self(things.into_iter().collect()))
    }

    pub fn row(line: Line) -> Input {
        Self::of([Thing::Row(line, None)])
    }
}

impl Stream for Fixed {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            pause().await;
            let some: Vec<Thing> = self.0.drain(..self.0.len().min(SOME)).collect();
            Ok((!some.is_empty()).then_some(Batch::Things(some)))
        })
    }
}

/// The bytes of files, one after the other.
pub struct Files {
    ctx: Ctx,
    paths: VecDeque<String>,
    from: u64,
    /// Bytes at a time.
    piece: usize,
}

impl Files {
    pub fn of(ctx: &Ctx, files: Vec<Found>) -> Res<Input> {
        Self::pieces(ctx, files, TEXT)
    }

    /// For whoever doesn't make lines of them.
    pub fn large(ctx: &Ctx, file: &Found) -> Res<Input> {
        Self::pieces(ctx, vec![file.clone()], 64 << 10)
    }

    fn pieces(ctx: &Ctx, files: Vec<Found>, piece: usize) -> Res<Input> {
        let (folders, files): (Vec<_>, Vec<_>) = files.into_iter().partition(Found::is_folder);
        let mut wrong: Vec<_> = folders.iter().map(|f| says(&f.path, &Fault::IsAFolder)).collect();
        if files.is_empty() && let Some(last) = wrong.pop() {
            wrong.into_iter().for_each(|why| ctx.fault(why));
            return Err(last);
        }
        wrong.into_iter().for_each(|why| ctx.fault(why));
        let paths: VecDeque<String> = files.into_iter().map(|f| f.path).collect();
        ctx.port.borrow_mut().reads.extend(paths.iter().cloned());
        Ok(Box::new(Self { ctx: ctx.clone(), paths, from: 0, piece }))
    }
}

impl Stream for Files {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            while let Some(path) = self.paths.front() {
                let data = self.ctx.read(path, self.from, self.piece).await?;
                if !data.is_empty() {
                    self.from += data.len() as u64;
                    return Ok(Some(Batch::Bytes(data)));
                }
                self.paths.pop_front();
                self.from = 0;
            }
            Ok(None)
        })
    }

    fn seek(&mut self, at: u64) -> bool {
        if self.paths.len() == 1 {
            self.from = at;
        }
        self.paths.len() == 1
    }
}

/// Where a [`Work`] puts what it says, one after the other.
#[derive(Clone, Default)]
pub struct Tap(Rc<RefCell<Option<Batch>>>);

impl Tap {
    /// Goes on once somebody has taken it.
    pub async fn give(&self, batch: Batch) {
        *self.0.borrow_mut() = Some(batch);
        poll_fn(|_| if self.0.borrow().is_none() { Ready(()) } else { Pending }).await;
    }

    pub async fn rows(&self, rows: Vec<String>) {
        self.give(Batch::Things(rows.into_iter().map(|words| Thing::Row(text::line(Ink::Normal, words), None)).collect())).await;
    }
}

/// Work whose words come out while it is done. It goes on only as long as somebody wants them.
pub struct Work {
    going: Option<Pin<Box<dyn Future<Output = Res<()>>>>>,
    tap: Tap,
}

impl Work {
    pub fn on<F: Future<Output = Res<()>> + 'static>(make: impl FnOnce(Tap) -> F) -> Input {
        let tap = Tap::default();
        Box::new(Self { going: Some(Box::pin(make(tap.clone()))), tap })
    }
}

impl Stream for Work {
    fn next(&mut self) -> Step<'_> {
        Box::pin(poll_fn(|cx| {
            let Some(going) = &mut self.going else { return Ready(Ok(None)) };
            let result = going.as_mut().poll(cx);
            if result.is_ready() {
                self.going = None;
            }
            match (self.tap.0.borrow_mut().take(), result) {
                (Some(batch), _) => Ready(Ok(Some(batch))),
                (None, Ready(result)) => Ready(result.map(|()| None)),
                (None, Pending) => Pending,
            }
        }))
    }
}

/// Makes lines of bytes; everything else passes.
pub struct Lines {
    input: Input,
    rest: Vec<u8>,
    /// Offers this line instead if it isn't text.
    or_else: Option<(Ctx, String)>,
    /// For a person: words of a talk don't wait for the end of their line.
    eager: Option<Ctx>,
    /// The last line was such a one: the next one goes on with it.
    half: bool,
}

impl Lines {
    pub fn on(input: Input) -> Self {
        Self { input, rest: Vec::new(), or_else: None, eager: None, half: false }
    }

    /// The next batch, or nothing if words have been waiting for it long enough.
    async fn more(&mut self) -> Res<Option<Option<Batch>>> {
        // A line feed may follow, or the rest of a letter.
        let whole = !self.rest.ends_with(b"\r") && core::str::from_utf8(&self.rest).err().is_none_or(|e| e.error_len().is_some());
        let Some(ctx) = self.eager.as_ref().filter(|_| !self.rest.is_empty() && whole && self.input.is_talk()) else {
            return self.input.next().await.map(Some);
        };
        let until = ctx.port.borrow().now + HALF_US;
        let mut next = self.input.next();
        poll_fn(|c| match next.as_mut().poll(c) {
            Ready(some) => Ready(some.map(Some)),
            Pending if ctx.port.borrow().now >= until => Ready(Ok(None)),
            Pending => Pending,
        })
        .await
    }

    fn cut(&mut self, end: bool) -> Vec<Thing> {
        let (mut rows, mut from, mut i) = (Vec::new(), 0, 0);
        let bytes = &self.rest;
        let row = |b: &[u8]| Thing::Row(if b.is_empty() { vec![] } else { text::line(Ink::Normal, text::decode(b)) }, None);
        while i < bytes.len() && rows.len() < SOME {
            // Whether a line feed follows isn't known yet.
            if bytes[i] == b'\r' && i + 1 == bytes.len() && !end {
                break;
            }
            if matches!(bytes[i], b'\n' | b'\r') {
                rows.push(row(&bytes[from..i]));
                i += if bytes[i..].starts_with(b"\r\n") { 2 } else { 1 };
                from = i;
            } else if i - from >= LONGEST && bytes[i] & 0xC0 != 0x80 {
                rows.push(row(&bytes[from..i]));
                from = i;
            } else {
                i += 1;
            }
        }
        if end && from < bytes.len() && rows.len() < SOME {
            rows.push(row(&bytes[from..]));
            from = bytes.len();
        }
        self.rest.drain(..from);
        rows
    }
}

/// Whether these are the first bytes of something that isn't a text.
pub fn is_binary(bytes: &[u8]) -> bool {
    let start = &bytes[..bytes.len().min(512)];
    let odd = start.iter().filter(|b| **b < 32 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C | 0x1B)).count();
    start.contains(&0) || odd * 8 > start.len()
}

impl Stream for Lines {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            loop {
                // A piece can have more lines than are made at once.
                let rows = self.cut(false);
                if !rows.is_empty() {
                    self.half = false;
                    pause().await;
                    return Ok(Some(Batch::Things(rows)));
                }
                let Some(more) = self.more().await? else {
                    self.half = true;
                    return Ok(Some(Batch::Things(self.cut(true))));
                };
                match more {
                    Some(Batch::Bytes(bytes)) => {
                        // Only the start tells.
                        if let Some((ctx, line)) = self.or_else.take().filter(|_| is_binary(&bytes)) {
                            ctx.out(Out::Lines(vec![text::line(Ink::Normal, "This isn't a text.")]));
                            ctx.out(Out::Buttons(vec![("Show its bytes".into(), line)]));
                            return Ok(None);
                        }
                        self.rest.extend(bytes);
                    }
                    Some(Batch::Things(mut things)) => {
                        // Bytes without a line feed stand before them.
                        for (i, line) in self.cut(true).into_iter().enumerate() {
                            match (line, things.get_mut(i)) {
                                (Thing::Row(mut start, _), Some(Thing::Row(line, _))) => {
                                    start.append(line);
                                    *line = start;
                                }
                                (line, _) => things.insert(i, line),
                            }
                        }
                        return Ok(Some(Batch::Things(things)));
                    }
                    None => {
                        let rows = self.cut(true);
                        return Ok((!rows.is_empty()).then_some(Batch::Things(rows)));
                    }
                }
            }
        })
    }
}

/// The next things of a pipe, bytes as lines.
pub(crate) async fn things(input: &mut Lines) -> Res<Option<Vec<Thing>>> {
    Ok(match input.next().await? {
        Some(Batch::Things(t)) => Some(t),
        _ => None,
    })
}

pub struct Hex {
    input: Input,
    rest: Vec<u8>,
    at: u64,
    /// Bytes to leave out.
    skip: u64,
    width: usize,
    /// The numbers of a C64's screen as letters, too.
    screen_codes: bool,
}

impl Hex {
    /// Rows in one turn: each has three pieces of text.
    const ROWS: usize = 64;

    pub fn on(input: Input, columns: usize, screen_codes: bool) -> Input {
        let width = if columns >= 74 { 16 } else { 8 };
        Box::new(Self { input, rest: Vec::new(), at: 0, skip: 0, width, screen_codes })
    }

    fn row(&self, at: u64, bytes: &[u8]) -> Thing {
        let mut numbers = String::with_capacity(3 * self.width);
        for i in 0..self.width {
            let gap = if i == 0 { "" } else if i == 8 { "  " } else { " " };
            numbers += gap;
            // Without `format!`: it took most of the time, and a memory has many bytes.
            let digit = |n: u8| char::from(b"0123456789abcdef"[n as usize]);
            numbers.extend(bytes.get(i).map_or([' '; 2], |b| [digit(b >> 4), digit(b & 15)]));
        }
        let letter = |b: &u8| match *b {
            1..=26 if self.screen_codes => char::from(b + 64),
            b @ 32..127 => char::from(b),
            _ => '.',
        };
        let wide = if self.width > 8 { "  " } else { " " };
        let line = vec![
            text::span(Ink::Dim, format!("{at:04x}{wide}")),
            text::span(Ink::Normal, numbers),
            text::span(Ink::Bright, format!("{wide}{}", bytes.iter().map(letter).collect::<String>())),
        ];
        Thing::Row(line, Some(Tag::Address(at)))
    }
}

impl Stream for Hex {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            loop {
                let mut end = false;
                // A row is many times as large as its bytes.
                let waits = self.rest.len() as u64 >= self.skip + (Self::ROWS * self.width) as u64;
                let next = if waits { Some(Batch::Bytes(Vec::new())) } else { self.input.next().await? };
                match next {
                    Some(Batch::Bytes(b)) => self.rest.extend(b),
                    Some(Batch::Things(t)) => t.iter().for_each(|t| self.rest.extend((t.text() + "\n").bytes())),
                    None => end = true,
                }
                let skipped = self.skip.min(self.rest.len() as u64);
                self.rest.drain(..skipped as usize);
                self.skip -= skipped;
                if waits {
                    pause().await;
                }
                let whole = if end { self.rest.len() } else { self.rest.len().min(Self::ROWS * self.width) / self.width * self.width };
                let rows: Vec<Thing> = self.rest[..whole].chunks(self.width).zip(0..).map(|(b, i)| self.row(self.at + i * self.width as u64, b)).collect();
                self.rest.drain(..whole);
                self.at += whole as u64;
                if end || !rows.is_empty() {
                    return Ok((!rows.is_empty()).then_some(Batch::Things(rows)));
                }
            }
        })
    }

    fn address(&mut self, at: u64) -> bool {
        let at = at / self.width as u64 * self.width as u64;
        self.at = at;
        if !self.input.seek(at) {
            self.skip = at;
        }
        true
    }
}

/// From a line (the first one is 1) or an address on.
pub struct From {
    input: Lines,
    first: u64,
    seen: u64,
}

impl From {
    pub fn on(mut input: Input, first: u64) -> Input {
        let first = if input.address(first) { 0 } else { first };
        Box::new(Self { input: Lines::on(input), first, seen: 0 })
    }
}

impl Stream for From {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            while let Some(mut some) = things(&mut self.input).await? {
                some.retain(|t| {
                    self.seen += 1;
                    match t {
                        Thing::Row(_, Some(Tag::Address(at))) => *at >= self.first,
                        _ => self.seen >= self.first,
                    }
                });
                if !some.is_empty() {
                    return Ok(Some(Batch::Things(some)));
                }
            }
            Ok(None)
        })
    }
}

pub struct Head {
    input: Lines,
    left: usize,
}

impl Head {
    pub fn on(input: Input, n: usize) -> Input {
        Box::new(Self { input: Lines::on(input), left: n })
    }
}

impl Stream for Head {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            if self.left == 0 {
                return Ok(None);
            }
            let Some(mut some) = things(&mut self.input).await? else { return Ok(None) };
            some.truncate(self.left);
            self.left -= some.len();
            Ok(Some(Batch::Things(some)))
        })
    }
}

/// One after the other.
pub struct Chain(VecDeque<Input>);

impl Chain {
    pub fn on(all: Vec<Input>) -> Input {
        Box::new(Self(all.into()))
    }
}

impl Stream for Chain {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            while let Some(first) = self.0.front_mut() {
                let batch = first.next().await?;
                if batch.is_some() {
                    return Ok(batch);
                }
                self.0.pop_front();
            }
            Ok(None)
        })
    }

    fn is_talk(&self) -> bool {
        self.0.len() == 1 && self.0[0].is_talk()
    }
}

/// So many at the end.
pub struct LastBytes {
    input: Input,
    n: usize,
    ended: bool,
}

impl LastBytes {
    pub fn on(input: Input, n: u64) -> Res<Input> {
        let n = usize::try_from(n).ok().filter(|n| *n <= MOST_KEPT).ok_or("tail: that many bytes don't fit into the memory")?;
        Ok(Box::new(Self { input, n, ended: false }))
    }
}

impl Stream for LastBytes {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            let mut kept = Vec::new();
            while !self.ended {
                match self.input.next().await? {
                    Some(batch) => kept.extend(batch.bytes()),
                    None => self.ended = true,
                }
                // Not for every piece: they all move.
                if self.ended || kept.len() > 2 * self.n + (64 << 10) {
                    kept.drain(..kept.len().saturating_sub(self.n));
                }
            }
            Ok((!kept.is_empty()).then_some(Batch::Bytes(kept)))
        })
    }
}

/// What is written to a file from now on, until Ctrl+C.
pub struct Follow {
    ctx: Ctx,
    path: String,
    from: u64,
}

impl Follow {
    pub fn on(ctx: &Ctx, file: &Found) -> Input {
        Box::new(Self { ctx: ctx.clone(), path: file.path.clone(), from: file.entry.size })
    }
}

impl Stream for Follow {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            loop {
                let size = self.ctx.find(&self.path).await?.entry.size;
                if size < self.from {
                    // It began anew.
                    self.from = 0;
                }
                if size > self.from {
                    let data = self.ctx.read(&self.path, self.from, TEXT).await?;
                    if !data.is_empty() {
                        self.from += data.len() as u64;
                        return Ok(Some(Batch::Bytes(data)));
                    }
                }
                let until = self.ctx.port.borrow().now + LOOK_US;
                poll_fn(|_| if self.ctx.port.borrow().now >= until { Ready(()) } else { Pending }).await;
            }
        })
    }

    fn is_talk(&self) -> bool {
        true
    }
}

/// Only some of the bytes.
pub struct Bytes {
    input: Input,
    skip: u64,
    left: u64,
}

impl Bytes {
    pub fn on(input: Input, skip: u64, left: u64) -> Input {
        Box::new(Self { input, skip, left })
    }
}

impl Stream for Bytes {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            while self.left > 0 {
                let Some(batch) = self.input.next().await? else { break };
                let mut bytes = batch.bytes();
                let skipped = self.skip.min(bytes.len() as u64);
                bytes.drain(..skipped as usize);
                self.skip -= skipped;
                bytes.truncate(usize::try_from(self.left).unwrap_or(usize::MAX));
                self.left -= bytes.len() as u64;
                if !bytes.is_empty() {
                    return Ok(Some(Batch::Bytes(bytes)));
                }
            }
            Ok(None)
        })
    }
}

pub struct Tail {
    input: Lines,
    n: usize,
    last: VecDeque<Thing>,
    bytes: usize,
    ended: bool,
}

impl Tail {
    pub fn on(input: Input, n: usize) -> Input {
        Box::new(Self { input: Lines::on(input), n: n.min(MOST_TO_SORT), last: VecDeque::new(), bytes: 0, ended: false })
    }
}

impl Stream for Tail {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            while !self.ended {
                match things(&mut self.input).await? {
                    Some(some) => {
                        self.bytes += some.iter().map(Thing::len).sum::<usize>();
                        self.last.extend(some);
                    }
                    None => self.ended = true,
                }
                let old = self.last.drain(..self.last.len().saturating_sub(self.n));
                self.bytes -= old.map(|t| t.len()).sum::<usize>();
                if self.bytes > MOST_KEPT {
                    return Err("tail: too much text, ask for fewer lines".into());
                }
            }
            pause().await;
            let some: Vec<Thing> = self.last.drain(..self.last.len().min(SOME)).collect();
            Ok((!some.is_empty()).then_some(Batch::Things(some)))
        })
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum By {
    #[default]
    Name,
    Number,
    /// 900, 1.5k, 2M
    Human,
    Size,
    Time,
}

#[derive(Clone, Copy, Default)]
pub struct Order {
    pub by: By,
    pub reverse: bool,
    /// Of several with the same key only the first.
    pub only: bool,
    /// Large and small letters are the same, as they always are in names of files.
    pub fold: bool,
    /// Numbers in a name count as numbers.
    pub version: bool,
    /// What stands between the fields, and from which to which the key is.
    pub fields: Option<Fields>,
}

pub struct Sort {
    input: Lines,
    how: Order,
    sorted: Option<VecDeque<Keyed>>,
}

/// `-t`, `-k 2,3`
#[derive(Clone, Copy)]
pub struct Fields {
    pub by: Option<char>,
    pub from: usize,
    pub to: usize,
}

impl Fields {
    fn of(&self, line: &str) -> String {
        let Some(by) = self.by else { return line.split_whitespace().skip(self.from - 1).take(self.to - self.from + 1).collect::<Vec<_>>().join(" ") };
        line.split(by).skip(self.from - 1).take(self.to - self.from + 1).collect::<Vec<_>>().join(by.encode_utf8(&mut [0; 4]))
    }
}

type Keyed = ((u64, String), Thing);

impl Order {
    /// The first line that should stand before the one above it.
    pub async fn wrong(&self, input: Input) -> Res<Option<String>> {
        let mut input = Lines::on(input);
        let mut last: Option<(u64, String)> = None;
        while let Some(some) = things(&mut input).await? {
            for t in some {
                let key = self.key(&t);
                let order = last.as_ref().map(|l| if self.reverse { key.cmp(l) } else { l.cmp(&key) });
                if order.is_some_and(|o| o.is_gt() || self.only && o.is_eq()) {
                    return Ok(Some(t.text()));
                }
                last = Some(key);
            }
            pause().await;
        }
        Ok(None)
    }

    fn key(&self, thing: &Thing) -> (u64, String) {
        let number = match (thing, self.by) {
            (t, By::Number | By::Human) => {
                let text = t.text();
                let text = self.fields.map_or(text.clone(), |f| f.of(&text));
                let n = if self.by == By::Human { human(&text) } else { crate::format::number(&text).0 };
                // In the order of the numbers: those less than 0 are the other way round.
                let bits = (n + 0.0).to_bits();
                if n < 0.0 { !bits } else { bits | 1 << 63 }
            }
            (Thing::Entry(Found { entry: Entry { size, .. }, .. }) | Thing::Row(_, Some(Tag::File { size, .. })), By::Size) => *size,
            // The newest first.
            (Thing::Entry(Found { entry: Entry { time, .. }, .. }) | Thing::Row(_, Some(Tag::File { time, .. })), By::Time) => u64::MAX - time,
            _ => 0,
        };
        let text = thing.text();
        // Those of `ls -l` are only text for whoever doesn't ask for a size or time.
        let fold = self.fold || matches!((thing, self.by), (Thing::Entry(_), _) | (Thing::Row(_, Some(Tag::File { .. })), By::Size | By::Time));
        let mut key = match self.fields {
            _ if matches!(self.by, By::Number | By::Human) => String::new(),
            None => text.clone(),
            Some(f) => f.of(&text),
        };
        if fold {
            key = key.chars().map(path::low).collect();
        }
        if self.version {
            key = version(&key);
        }
        // The whole line decides between those with the same key.
        if !self.only && (fold || self.version || self.fields.is_some() || matches!(self.by, By::Number | By::Human)) {
            key.push('\0');
            key += &text;
        }
        (number, key)
    }
}

/// `1.5k`, `2M`: as many bytes.
fn human(text: &str) -> f64 {
    let (n, end) = crate::format::number(text);
    let power = text[end..].chars().next().and_then(|c| "KMGTP".find(c.to_ascii_uppercase())).map_or(0, |i| i + 1);
    n * (1u64 << (10 * power)) as f64
}

/// Letters that are in order as the numbers in the text are: how long each is stands before it.
fn version(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while !rest.is_empty() {
        let other = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
        out += &rest[..other];
        rest = &rest[other..];
        let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let number = rest[..end].trim_start_matches('0');
        if end > 0 {
            // Still among the digits, so that it stands where numbers stand.
            out += &format!("0{:05}{number}", number.len().min(99_999));
        }
        rest = &rest[end..];
    }
    out
}

impl Sort {
    pub fn on(input: Input, how: Order) -> Input {
        Box::new(Self { input: Lines::on(input), how, sorted: None })
    }

    /// In small steps: runs that are sorted, then two of them into one until there is only one.
    async fn sort(&mut self) -> Res<VecDeque<Keyed>> {
        let mut runs: VecDeque<VecDeque<Keyed>> = VecDeque::new();
        let (mut n, mut bytes) = (0, 0);
        while let Some(some) = things(&mut self.input).await? {
            n += some.len();
            bytes += some.iter().map(Thing::len).sum::<usize>();
            if bytes > MOST_KEPT {
                return Err("sort: too much text".into());
            }
            if n > MOST_TO_SORT {
                return Err(format!("sort: more than {MOST_TO_SORT} lines"));
            }
            let mut some = some.into_iter().peekable();
            while some.peek().is_some() {
                let mut run: Vec<Keyed> = some.by_ref().take(SOME).map(|t| (self.how.key(&t), t)).collect();
                run.sort_by(|a, b| a.0.cmp(&b.0));
                runs.push_back(run.into());
                pause().await;
            }
        }
        let mut moved = 0usize;
        while runs.len() > 1 {
            let mut next = VecDeque::new();
            while let Some(mut a) = runs.pop_front() {
                let mut b = runs.pop_front().unwrap_or_default();
                let mut both = VecDeque::with_capacity(a.len() + b.len());
                while let (Some(x), Some(y)) = (a.front(), b.front()) {
                    let from = if y.0 < x.0 { &mut b } else { &mut a };
                    both.extend(from.pop_front());
                    moved += 1;
                    if moved.is_multiple_of(500) {
                        pause().await;
                    }
                }
                both.append(&mut a);
                both.append(&mut b);
                next.push_back(both);
            }
            runs = next;
            pause().await;
        }
        let mut all = runs.pop_front().unwrap_or_default();
        if self.how.only {
            let mut last: Option<(u64, String)> = None;
            all.retain(|(key, _)| {
                let new = last.as_ref() != Some(key);
                if new {
                    last = Some(key.clone());
                }
                new
            });
        }
        Ok(all)
    }
}

impl Stream for Sort {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            if self.sorted.is_none() {
                self.sorted = Some(self.sort().await?);
            }
            pause().await;
            let Some(sorted) = &mut self.sorted else { return Ok(None) };
            let mut next = || if self.how.reverse { sorted.pop_back() } else { sorted.pop_front() };
            let some: Vec<Thing> = core::iter::from_fn(&mut next).take(SOME).map(|(_, t)| t).collect();
            Ok((!some.is_empty()).then_some(Batch::Things(some)))
        })
    }
}

/// How much it was, as one line.
#[derive(Clone, Copy, Default)]
pub struct Count {
    /// Ends of lines, words, letters, bytes.
    pub text: [usize; 4],
    /// The last line has no end.
    open: bool,
    entries: usize,
    size: u64,
}

impl Count {
    pub fn add(&mut self, other: &Self) {
        self.text.iter_mut().zip(other.text).for_each(|(a, b)| *a += b);
    }

    /// The numbers that `wc` was asked for. All, if it wasn't told which.
    pub fn numbers(&self, only: &str) -> Vec<usize> {
        let only = if only.is_empty() { "lwc" } else { only };
        ['l', 'w', 'm', 'c'].iter().zip(self.text).filter(|(c, _)| only.contains(**c)).map(|(_, n)| n).collect()
    }

    /// For a person.
    pub fn words(&self) -> String {
        if self.entries > 0 {
            let things = if self.entries == 1 { "1 entry".into() } else { format!("{} entries", self.entries) };
            return format!("{things}  {}", text::size(self.size));
        }
        let [lines, words, _, bytes] = self.text;
        // The last line counts without its end, too.
        format!("{}  {}  {}", text::count(lines + self.open as usize, "line"), text::count(words, "word"), text::count(bytes, "byte"))
    }
}

pub async fn count(mut input: Input) -> Res<Count> {
    let (mut lines, mut words, mut letters, mut bytes, mut entries, mut size) = (0, 0, 0, 0, 0, 0);
    let mut in_word = false;
    let mut open = false;
    while let Some(batch) = input.next().await? {
        match batch {
            Batch::Bytes(b) => {
                bytes += b.len();
                for c in &b {
                    lines += (*c == b'\n') as usize;
                    // Those of two and more bytes count once.
                    letters += (*c & 0xC0 != 0x80) as usize;
                    let space = c.is_ascii_whitespace();
                    words += (!space && !in_word) as usize;
                    in_word = !space;
                }
                open = b.last() != Some(&b'\n');
            }
            Batch::Things(things) => {
                for t in things {
                    if let Thing::Entry(f) = &t {
                        entries += 1;
                        size += f.entry.size;
                    }
                    let text = t.text();
                    lines += 1;
                    words += text.split_whitespace().count();
                    letters += text.chars().count() + 1;
                    bytes += text.len() + 1;
                }
            }
        }
    }
    Ok(Count { text: [lines, words, letters, bytes], open, entries, size })
}

/// Names in one list.
const MOST_ITEMS: usize = 2000;

fn show_names(ctx: &Ctx, entries: Vec<Found>) {
    if !entries.is_empty() {
        let (items, targets) = entries.into_iter().map(item).unzip();
        ctx.out(Out::Items { items, targets });
    }
}

/// The end of a pipe that is the screen.
pub async fn show(ctx: &Ctx, input: Input, nothing: &str) -> Res<()> {
    let name = ctx.port.borrow().reads.last().cloned().unwrap_or_default();
    let typed = crate::parse::quote(&path::typed(&ctx.folder, &name), false);
    let mut input = Lines { or_else: Some((ctx.clone(), format!("hex {typed}"))), eager: Some(ctx.clone()), ..Lines::on(input) };
    let mut any = false;
    let mut entries: Vec<Found> = Vec::new();
    let (mut named, mut more) = (0, 0);
    let say = |rows: &mut Vec<Line>| {
        if !rows.is_empty() {
            ctx.out(Out::Lines(core::mem::take(rows)));
        }
    };
    while let Some(some) = things(&mut input).await? {
        any |= !some.is_empty();
        let mut rows = Vec::new();
        for t in some {
            match t {
                Thing::Entry(_) if named == MOST_ITEMS => more += 1,
                Thing::Entry(mut f) => {
                    if f.note.is_none() {
                        f.note = Some(match f.entry.kind {
                            // A state has its age in its name.
                            Kind::Folder | Kind::State => String::new(),
                            Kind::Value => text::decode(&ctx.read(&f.path, 0, 24).await?).trim().into(),
                            Kind::File | Kind::Game => text::size(f.entry.size),
                        });
                    }
                    // Each in its place, as `ls -R` has names above them.
                    say(&mut rows);
                    entries.push(f);
                    named += 1;
                }
                Thing::Setting(name, _) => ctx.out(Out::Slider(name)),
                Thing::Row(line, _) => {
                    show_names(ctx, core::mem::take(&mut entries));
                    rows.push(text::clean(line));
                }
            }
        }
        say(&mut rows);
        if input.half {
            ctx.port.borrow_mut().open = true;
        }
    }
    if any {
        ctx.port.borrow_mut().open = input.input.is_open();
    }
    if !any && !nothing.is_empty() {
        ctx.out(Out::Lines(vec![text::line(Ink::Dim, nothing)]));
    }
    show_names(ctx, entries);
    if more > 0 {
        ctx.out(Out::Lines(vec![text::line(Ink::Dim, format!("and {more} more: | grep finds them"))]));
    }
    Ok(())
}

fn item(f: Found) -> (Item, Target) {
    (Item { name: f.entry.name, note: f.note.unwrap_or_default(), is_folder: f.entry.kind == Kind::Folder }, Target::Path(f.path, f.entry.kind))
}

const PIECE: usize = 8192;

/// The end of a pipe that is a file.
pub async fn store(ctx: &Ctx, mut input: Input, typed: &str, append: bool) -> Res<()> {
    let target = ctx.whole(typed);
    if target == NULL {
        while input.next().await?.is_some() {}
        return Ok(());
    }
    let found = ctx.look(&target).await?;
    if let Some(f) = found.as_ref().filter(|f| f.is_folder()) {
        return Err(says(&f.path, &Fault::IsAFolder));
    }
    let path = found.as_ref().map_or(target, |f| f.path.clone());
    if ctx.port.borrow().reads.iter().any(|r| path::same(r, &path)) {
        return Err(format!("{}: is being read by the same line", path::shown(&path)));
    }
    match found {
        Some(f) if f.entry.kind == Kind::Value => store_value(ctx, input, &path).await,
        found if append && (found.is_some() || !is_far(&path)) => {
            let mut to = Behind::on(ctx, &path, found.map(|f| f.entry.size)).map_err(|f| says(&path, &f))?;
            let done = store_behind(input, &path, &mut to).await;
            if done.is_err() {
                to.give_up().await;
            }
            done
        }
        found => {
            let mut to = Writer::on(ctx, &path, found.is_some()).await;
            let done = store_all(input, &path, &mut to).await;
            if done.is_err() {
                to.give_up().await;
            }
            done
        }
    }
}

/// The next piece for a file, empty at the end.
async fn piece(input: &mut Input) -> Res<Vec<u8>> {
    let mut data = Vec::new();
    while data.len() < PIECE {
        match input.next().await? {
            Some(batch) => data.extend(batch.bytes()),
            None => break,
        }
    }
    Ok(data)
}

async fn store_all(mut input: Input, path: &str, to: &mut Writer) -> Res<()> {
    loop {
        let data = piece(&mut input).await?;
        if data.is_empty() {
            return to.finish().await.map_err(|f| says(path, &f));
        }
        to.write(data).await.map_err(|f| says(path, &f))?;
    }
}

async fn store_behind(mut input: Input, path: &str, to: &mut Behind) -> Res<()> {
    loop {
        let data = piece(&mut input).await?;
        if data.is_empty() {
            return to.finish().await.map_err(|f| says(path, &f));
        }
        to.write(data).await.map_err(|f| says(path, &f))?;
    }
}

async fn store_value(ctx: &Ctx, mut input: Input, path: &str) -> Res<()> {
    let data = piece(&mut input).await?;
    if data.len() >= PIECE {
        return Err(format!("{}: too long for a value", path::shown(path)));
    }
    ctx.write(path, 0, text::decode(&data).trim().into()).await
}
