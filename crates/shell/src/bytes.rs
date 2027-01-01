//! Bytes and lines as scripts want them: `strings`, `xxd`, `od`, `yes`, `join` and `split`.

use crate::{
    more::made,
    path,
    safe::Writer,
    streams::{Batch, Input, Step, Stream},
    sums::through,
    table::Flags,
    text,
    texts::Texts,
    work::{Ctx, Res, pause, says},
};
use alloc::{boxed::Box, format, string::String, vec::Vec};
use core::cmp::Ordering;

fn value(flags: &Flags, option: char) -> Option<&str> {
    flags.iter().rfind(|f| f.0 == option).map(|f| f.1.as_str())
}

/// Of an option that takes a number: `512`, `0x200`, `4k`.
fn number(command: &str, flags: &Flags, option: char) -> Res<Option<u64>> {
    let Some(typed) = value(flags, option) else { return Ok(None) };
    let (digits, unit) = [('k', 10), ('K', 10), ('m', 20), ('M', 20)].iter().find_map(|(c, by)| Some((typed.strip_suffix(*c)?, *by))).unwrap_or((typed, 0));
    text::number(digits).and_then(|n| n.checked_mul(1 << unit)).map(Some).ok_or_else(|| format!("{command}: -{option} {typed} isn't a number"))
}

/// Texts of at least so many letters in whatever it is.
pub fn strings(input: Input, flags: &Flags) -> Res<Input> {
    let least = number("strings", flags, 'n')?.unwrap_or(4).clamp(1, 1000) as usize;
    let base = value(flags, 't').map(|b| match b { "d" => Ok(10), "o" => Ok(8), "x" => Ok(16), _ => Err("strings: -t d, -t o or -t x") }).transpose()?;
    let (mut at, mut run, mut told) = (0u64, Vec::new(), false);
    Ok(through(input, move |bytes, out| {
        for b in bytes.iter().map(Some).chain(bytes.is_empty().then_some(None)) {
            match b {
                Some(b @ (b' '..=b'~' | b'\t')) => {
                    run.push(*b);
                    // Long ones go on their way before they end.
                    if run.len() == least || told {
                        if !told {
                            let start = at + 1 - least as u64;
                            match base {
                                Some(8) => out.extend(format!("{start:7o} ").bytes()),
                                Some(10) => out.extend(format!("{start:7} ").bytes()),
                                Some(_) => out.extend(format!("{start:7x} ").bytes()),
                                None => (),
                            }
                        }
                        told = true;
                        out.append(&mut run);
                    }
                }
                _ => {
                    if told {
                        out.push(b'\n');
                    }
                    run.clear();
                    told = false;
                }
            }
            at += 1;
        }
        Ok(())
    }))
}

/// Leaves out what is before `skip` and behind `most` bytes more.
struct Window {
    skip: u64,
    most: u64,
}

impl Window {
    fn of<'a>(&mut self, bytes: &'a [u8]) -> &'a [u8] {
        let skipped = self.skip.min(bytes.len() as u64);
        let some = &bytes[skipped as usize..];
        let some = &some[..some.len().min(usize::try_from(self.most).unwrap_or(usize::MAX))];
        self.skip -= skipped;
        self.most -= some.len() as u64;
        some
    }
}

/// `room`: letters in a line, if somebody looks at it. With fewer than 68 it shows eight bytes in one.
pub fn xxd(input: Input, flags: &Flags, room: Option<usize>) -> Res<Input> {
    let has = |c: char| flags.iter().any(|f| f.0 == c);
    let plain = has('p');
    if has('r') {
        return Ok(if plain { from_plain(input) } else { from_xxd(input) });
    }
    let width = number("xxd", flags, 'c')?.unwrap_or(match room { Some(n) if plain => (n as u64 / 2).clamp(1, 30), Some(..68) => 8, _ if plain => 30, _ => 16 }).clamp(1, 256) as usize;
    let group = number("xxd", flags, 'g')?.map_or(2, |g| if g == 0 { width } else { g.min(256) as usize });
    let mut window = Window { skip: number("xxd", flags, 's')?.unwrap_or(0), most: number("xxd", flags, 'l')?.unwrap_or(u64::MAX) };
    let (large, mut at, mut rest) = (has('u'), window.skip, Vec::new());
    Ok(through(input, move |bytes, out| {
        rest.extend(window.of(bytes));
        let whole = if bytes.is_empty() { rest.len() } else { rest.len() / width * width };
        for row in rest[..whole].chunks(width) {
            let digits = |b: &u8| if large { format!("{b:02X}") } else { format!("{b:02x}") };
            if plain {
                row.iter().for_each(|b| out.extend(digits(b).bytes()));
            } else {
                out.extend(format!("{at:08x}: ").bytes());
                for i in 0..width {
                    out.extend(row.get(i).map_or("  ".into(), digits).bytes());
                    if (i + 1) % group == 0 || i + 1 == width {
                        out.push(b' ');
                    }
                }
                out.push(b' ');
                out.extend(row.iter().map(|b| if matches!(b, b' '..=b'~') { *b } else { b'.' }));
            }
            out.push(b'\n');
            at += row.len() as u64;
        }
        rest.drain(..whole);
        Ok(())
    }))
}

/// Two digits are a byte, whatever stands between them.
fn from_plain(input: Input) -> Input {
    let mut half = None;
    through(input, move |bytes, out| {
        for b in bytes {
            let Some(digit) = char::from(*b).to_digit(16) else { continue };
            half = match half {
                None => Some(digit),
                Some(high) => {
                    out.push((high << 4 | digit) as u8);
                    None
                }
            };
        }
        Ok(())
    })
}

/// Bytes that a line may leave out: they are zeros then.
const MOST_ZEROS: u64 = 1 << 20;

/// What `xxd` has written, also if somebody changed its bytes: the letters at the end count for nothing.
fn from_xxd(input: Input) -> Input {
    let (mut line, mut at) = (Vec::new(), 0u64);
    through(input, move |bytes, out| {
        for b in bytes.iter().chain(bytes.is_empty().then_some(&b'\n')) {
            if *b != b'\n' {
                if line.len() < 4096 {
                    line.push(*b);
                }
                continue;
            }
            let text = text::decode(&core::mem::take(&mut line));
            let Some((place, rest)) = text.split_once(':') else { continue };
            let place = u64::from_str_radix(place.trim(), 16).map_err(|_| format!("xxd: {place} isn't an address"))?;
            if place < at || place - at > MOST_ZEROS {
                return Err(format!("xxd: the address {place:x} doesn't follow what was before it"));
            }
            out.resize(out.len() + (place - at) as usize, 0);
            at = place;
            let digits = rest.trim_start().split("  ").next().unwrap_or("");
            let digits: Vec<u32> = digits.chars().map_while(|c| if c == ' ' { Some(None) } else { c.to_digit(16).map(Some) }).flatten().collect();
            for two in digits.as_chunks::<2>().0 {
                out.push((two[0] << 4 | two[1]) as u8);
                at += 1;
            }
        }
        Ok(())
    })
}

/// How `od` shows some bytes: the letter of `-t`, how many bytes make one, and how wide that is.
#[derive(Clone, Copy)]
struct Shape {
    letter: char,
    size: usize,
    width: usize,
    /// `z`: with the letters behind it.
    letters: bool,
}

impl Shape {
    fn new(typed: &str) -> Option<Self> {
        let (typed, letters) = typed.strip_suffix('z').map_or((typed, false), |t| (t, true));
        let mut rest = typed.chars();
        let letter = rest.next()?;
        let size = match rest.as_str() {
            "" if matches!(letter, 'c' | 'a') => 1,
            "" => 4,
            size if letter != 'c' => size.parse().ok().filter(|n| [1, 2, 4, 8].contains(n))?,
            _ => return None,
        };
        let i = (size as u32).ilog2() as usize;
        let width = match letter {
            'c' => 3,
            'x' => 2 * size,
            'o' => [3, 6, 11, 22][i],
            'u' => [3, 5, 10, 20][i],
            'd' => [4, 6, 11, 20][i],
            _ => return None,
        };
        Some(Self { letter, size, width, letters })
    }

    fn show(&self, bytes: &[u8], wide: usize) -> String {
        let width = self.width;
        let n = bytes.iter().rev().fold(0u64, |n, b| n << 8 | u64::from(*b));
        let n = match self.letter {
            'x' => format!(" {n:0width$x}"),
            'o' => format!(" {n:0width$o}"),
            'u' => format!(" {n:width$}"),
            'd' => {
                let unused = 64 - 8 * self.size as u32;
                format!(" {:width$}", (n << unused) as i64 >> unused)
            }
            _ => {
                let name = [(0, "\\0"), (7, "\\a"), (8, "\\b"), (9, "\\t"), (10, "\\n"), (11, "\\v"), (12, "\\f"), (13, "\\r")].iter().find(|c| c.0 == n).map(|c| String::from(c.1));
                format!(" {:>3}", name.unwrap_or_else(|| if matches!(n, 32..127) { String::from(n as u8 as char) } else { format!("{n:03o}") }))
            }
        };
        format!("{n:>wide$}")
    }
}

pub fn od(input: Input, flags: &Flags, room: Option<usize>) -> Res<Input> {
    let mut shapes = Vec::new();
    for (c, typed) in flags {
        match c {
            't' => shapes.push(Shape::new(typed).ok_or_else(|| format!("od: -t {typed} isn't like x1, o2, d4, u8 or c"))?),
            'c' => shapes.extend(Shape::new("c")),
            'b' => shapes.extend(Shape::new("o1")),
            'x' => shapes.extend(Shape::new("x2")),
            'd' => shapes.extend(Shape::new("u2")),
            _ => (),
        }
    }
    if shapes.is_empty() {
        shapes.extend(Shape::new("o2"));
    }
    // Several stand below each other: as wide as the widest one, for so many bytes.
    let block = shapes.iter().map(|s| s.size).max().unwrap_or(1);
    let wide = shapes.iter().map(|s| (s.width + 1) * (block / s.size)).max().unwrap_or(1);
    let base = match value(flags, 'A') {
        None | Some("o") => 'o',
        Some(b @ ("d" | "x" | "n")) => char::from(b.as_bytes()[0]),
        Some(other) => return Err(format!("od: -A {other} isn't d, o, x or n")),
    };
    // The address, and behind the bytes their letters, if they are wanted.
    let fits = |bytes: usize| 7 + bytes / block * wide + if shapes.iter().any(|s| s.letters) { bytes + 4 } else { 0 } <= room.unwrap_or(usize::MAX);
    let width = number("od", flags, 'w')?.map_or_else(|| [16, 8, 4].into_iter().find(|n| *n >= block && fits(*n)).unwrap_or(block.max(4)), |w| w as usize);
    if width == 0 || width > 256 || !width.is_multiple_of(block) {
        return Err(format!("od: -w {width} doesn't fit"));
    }
    let mut window = Window { skip: number("od", flags, 'j')?.unwrap_or(0), most: number("od", flags, 'N')?.unwrap_or(u64::MAX) };
    let all = flags.iter().any(|f| f.0 == 'v');
    let (mut at, mut rest, mut before, mut same) = (window.skip, Vec::new(), Vec::new(), false);
    let address = move |at: u64| match base {
        'o' => format!("{at:07o}"),
        'd' => format!("{at:07}"),
        'x' => format!("{at:06x}"),
        _ => String::new(),
    };
    Ok(through(input, move |bytes, out| {
        rest.extend(window.of(bytes));
        let whole = if bytes.is_empty() { rest.len() } else { rest.len() / width * width };
        for row in rest[..whole].chunks(width) {
            // The same again: one * for all of them.
            if !all && row == &before[..] {
                if !core::mem::replace(&mut same, true) {
                    out.extend(b"*\n");
                }
            } else {
                same = false;
                let begin = address(at);
                for (i, shape) in shapes.iter().enumerate() {
                    out.extend(if i == 0 { begin.clone() } else { " ".repeat(begin.len()) }.bytes());
                    let n = block / shape.size;
                    // The room between them is shared as evenly as it goes.
                    let spare = |i: usize| (wide - (shape.width + 1) * n) * i / n;
                    row.chunks(shape.size).enumerate().for_each(|(i, b)| out.extend(shape.show(b, shape.width + 1 + spare(n - i % n) - spare(n - i % n - 1)).bytes()));
                    if shape.letters {
                        out.extend(" ".repeat((width - row.len()) / block * wide + 2).bytes());
                        out.push(b'>');
                        out.extend(row.iter().map(|b| if matches!(b, b' '..=b'~') { *b } else { b'.' }));
                        out.push(b'<');
                    }
                    out.push(b'\n');
                }
                before = row.into();
            }
            at += row.len() as u64;
        }
        rest.drain(..whole);
        if bytes.is_empty() && base != 'n' {
            out.extend(format!("{}\n", address(at)).bytes());
        }
        Ok(())
    }))
}

struct Yes(Vec<u8>);

impl Stream for Yes {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            pause().await;
            Ok(Some(Batch::Bytes(self.0.clone())))
        })
    }
}

/// The same line again and again, until nobody reads it any more.
pub fn yes(words: &[&str]) -> Input {
    let line = if words.is_empty() { "y\n".into() } else { words.join(" ") + "\n" };
    Box::new(Yes(line.repeat((1000 / line.len()).max(1)).into_bytes()))
}

/// Lines with the same key that are kept.
const MOST_SAME: usize = 10_000;

/// A line in its fields.
struct Fields {
    key: String,
    others: Vec<String>,
    line: String,
}

struct Side {
    texts: Texts,
    /// Which field is the key.
    at: usize,
    by: Option<char>,
    next: Option<Fields>,
}

impl Side {
    async fn step(&mut self) -> Res<Option<Fields>> {
        let new = self.texts.next().await?.map(|line| {
            let mut others: Vec<String> = match self.by {
                Some(by) => line.split(by).map(String::from).collect(),
                None => line.split([' ', '\t']).filter(|w| !w.is_empty()).map(String::from).collect(),
            };
            let key = if self.at < others.len() { others.remove(self.at) } else { String::new() };
            Fields { key, others, line }
        });
        Ok(core::mem::replace(&mut self.next, new))
    }
}

/// Lines of two sorted files that have the same key.
pub fn join(a: Input, b: Input, flags: &Flags) -> Res<Input> {
    let field = |c: char| -> Res<usize> { Ok(number("join", flags, c)?.or(number("join", flags, 'j')?).unwrap_or(1).max(1) as usize - 1) };
    let by = value(flags, 't').and_then(|t| t.chars().next());
    let side = |input, c| -> Res<Side> { Ok(Side { texts: Texts::on(input), at: field(c)?, by, next: None }) };
    let (mut a, mut b) = (side(a, '1')?, side(b, '2')?);
    // Which file's lines without a partner are shown, and whether only those.
    let alone = |n: &str| flags.iter().any(|f| matches!(f.0, 'a' | 'v') && f.1 == n);
    if let Some(f) = flags.iter().find(|f| matches!(f.0, 'a' | 'v') && f.1 != "1" && f.1 != "2") {
        return Err(format!("join: -{} is for the first file, 1, or the second one, 2", f.0));
    }
    let (first, second, only) = (alone("1"), alone("2"), flags.iter().any(|f| f.0 == 'v'));
    Ok(made(move |mouth| async move {
        let gap = String::from(by.unwrap_or(' '));
        let row = |fields: &[&[String]], key: &str| {
            let mut line = String::from(key);
            fields.iter().flat_map(|f| f.iter()).for_each(|w| line.extend([gap.as_str(), w]));
            line
        };
        a.step().await?;
        b.step().await?;
        let mut n = 0u32;
        loop {
            n += 1;
            if n.is_multiple_of(256) {
                pause().await;
            }
            let order = match (&a.next, &b.next) {
                (None, None) => return Ok(()),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (Some(a), Some(b)) => a.key.cmp(&b.key),
            };
            match order {
                Ordering::Less => {
                    let Some(l) = a.step().await?.filter(|_| first) else { continue };
                    mouth.line(&row(&[&l.others], &l.key)).await;
                }
                Ordering::Greater => {
                    let Some(l) = b.step().await?.filter(|_| second) else { continue };
                    mouth.line(&row(&[&l.others], &l.key)).await;
                }
                Ordering::Equal => {
                    // Each of the one with each of the other.
                    let Some(mut left) = a.step().await? else { continue };
                    let mut right = Vec::new();
                    while b.next.as_ref().is_some_and(|l| l.key == left.key) {
                        right.extend(b.step().await?);
                        if right.len() > MOST_SAME {
                            return Err(format!("join: more than {MOST_SAME} lines with the same key: {}", text::short(left.line, 40)));
                        }
                    }
                    loop {
                        for r in right.iter().filter(|_| !only) {
                            mouth.line(&row(&[&left.others, &r.others], &left.key)).await;
                        }
                        if a.next.as_ref().is_none_or(|l| l.key != left.key) {
                            break;
                        }
                        let Some(next) = a.step().await? else { break };
                        left = next;
                    }
                }
            }
        }
    }))
}

/// Files that are made at most: a folder with more is slow for everybody.
const MOST_PARTS: usize = 1000;
/// Written at once.
const PIECE: usize = 32 << 10;

/// `aa`, `ab` ... or `00`, `01` ...
fn part(n: usize, letters: usize, digits: bool) -> Option<String> {
    let base = if digits { 10 } else { 26 };
    let mut name = Vec::new();
    let mut rest = n;
    for _ in 0..letters {
        name.push(if digits { b'0' } else { b'a' } + (rest % base) as u8);
        rest /= base;
    }
    name.reverse();
    (rest == 0).then(|| text::decode(&name))
}

/// Pieces of a file as files of their own.
pub async fn split(ctx: &Ctx, mut input: Input, prefix: &str, flags: &Flags) -> Res<()> {
    let bytes = number("split", flags, 'b')?;
    let most = bytes.or(number("split", flags, 'l')?).unwrap_or(1000);
    let letters = number("split", flags, 'a')?.unwrap_or(2).clamp(1, 8) as usize;
    let digits = flags.iter().any(|f| f.0 == 'd');
    if most == 0 {
        return Err("split: pieces of nothing never end".into());
    }
    let (mut n, mut left) = (0, most);
    let mut to: Option<Writer> = None;
    let mut waiting = Vec::new();
    loop {
        let batch = input.next().await?;
        let ended = batch.is_none();
        let data = batch.map(Batch::bytes).unwrap_or_default();
        let mut rest = &data[..];
        while !rest.is_empty() {
            // How much of it goes into this one, and how much that is as it is counted.
            let (len, counted) = match bytes {
                Some(_) => {
                    let len = rest.len().min(usize::try_from(left).unwrap_or(usize::MAX));
                    (len, len as u64)
                }
                None => match rest.iter().enumerate().filter(|(_, b)| **b == b'\n').take(usize::try_from(left).unwrap_or(usize::MAX)).fold((0, 0), |(_, n), (i, _)| (i + 1, n + 1)) {
                    (end, n) if n == left => (end, n),
                    (_, n) => (rest.len(), n),
                },
            };
            if to.is_none() {
                let name = part(n, letters, digits).filter(|_| n < MOST_PARTS).ok_or_else(|| format!("split: that would be more than {n} files"))?;
                let whole = ctx.whole(&format!("{prefix}{name}"));
                if ctx.port.borrow().reads.iter().any(|r| path::same(r, &whole)) {
                    return Err(format!("{}: is being read by the same line", path::shown(&whole)));
                }
                let over = ctx.look(&whole).await?.is_some();
                to = Some(Writer::on(ctx, &whole, over).await);
                n += 1;
            }
            waiting.extend(&rest[..len]);
            rest = &rest[len..];
            left -= counted;
            if left == 0 {
                store(&mut to, &mut waiting, true).await?;
                left = most;
            }
        }
        if ended {
            return store(&mut to, &mut waiting, true).await;
        }
        if waiting.len() >= PIECE {
            store(&mut to, &mut waiting, false).await?;
        }
    }
}

async fn store(to: &mut Option<Writer>, waiting: &mut Vec<u8>, ends: bool) -> Res<()> {
    let Some(writer) = to else { return Ok(()) };
    let mut done = Ok(());
    if !waiting.is_empty() {
        done = writer.write(core::mem::take(waiting)).await;
    }
    if done.is_ok() && ends {
        done = writer.finish().await;
    }
    if let Err(why) = done {
        let why = says(writer.path(), &why);
        writer.give_up().await;
        return Err(why);
    }
    if ends {
        *to = None;
    }
    Ok(())
}
