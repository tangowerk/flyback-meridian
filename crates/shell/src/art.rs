//! `art`: a picture made of letters, another one each time. It is a painting of the Cleveland Museum of Art, whose Open Access gives away the pictures of works that
//! nobody has rights to (CC0), and a way for programs to ask for them: <https://www.clevelandart.org/open-access-api>. Nothing about whoever asks goes there.
//! Without a network one of our own is there. Files of others work, too: pictures, and drawings for a terminal.

use crate::{
    commands::say_all,
    fetch,
    parse::Word,
    streams::Input,
    table::{Flags, how_to},
    text,
    work::{Ctx, Out, Res, pause},
};
use alloc::{collections::BTreeMap, format, string::{String, ToString}, sync::Arc, vec, vec::Vec};
use core::cmp::Reverse;
use flyback_classic::text::clean;
use flyback_home::{Cell, Cells, Letters, Photo};
use flyback_pictures::{Decoder, Goal, Picture, look};
use flyback_tty::{Kind, Terminal};
use flyback_web::{Json, Url};

const ASKS: &str = "https://openaccess-api.clevelandart.org/api/artworks/?cc0=1&has_image=1&type=Painting&technique=oil&limit=1&fields=title,creators,creation_date,share_license_status,images,url&skip=";
/// Where its pictures are: this, or something before it.
const MUSEUM: &str = ".clevelandart.org";
/// So many there are at the least; the answer says how many it really are.
const PAINTINGS: u64 = 900;
/// Of an answer, a painting, and a file of somebody.
const MOST_WORDS: usize = 256 << 10;
const MOST_PICTURE: usize = 4 << 20;
pub const MOST_FILE: usize = 8 << 20;
/// Memory for reading a picture.
const ROOM: usize = 12 << 20;
/// Lines of a painting, with small letters and with large ones: what is said about it has to fit below. And those of a drawing.
const HEIGHT: usize = 18;
const HEIGHT_LARGE: usize = 14;
const LONGEST: usize = 100;
const WIDEST: usize = 160;
/// Letters and where they have their dots: left and right, in three rows, 9 is all of it. Worked out from crates/intro/src/font8x8.bin, without those that look
/// like one before them.
#[rustfmt::skip]
const SHAPES: [(u8, [u8; 6]); 61] = [
    (b' ', [0, 0, 0, 0, 0, 0]), (b'.', [0, 0, 0, 0, 3, 0]), (b'\'', [4, 0, 0, 0, 0, 0]), (b':', [3, 0, 0, 0, 3, 0]), (b'_', [0, 0, 0, 0, 3, 3]), (b'-', [0, 0, 4, 2, 0, 0]),
    (b'=', [3, 2, 0, 0, 3, 2]), (b'|', [2, 2, 1, 1, 2, 2]), (b'/', [1, 4, 4, 0, 2, 0]), (b'\\', [4, 0, 1, 3, 0, 2]), (b'+', [3, 0, 7, 2, 2, 0]), (b'%', [3, 3, 3, 1, 3, 3]),
    (b'*', [3, 3, 7, 7, 2, 2]), (b'@', [6, 5, 7, 7, 4, 1]), (b'#', [6, 5, 7, 6, 3, 3]), (b'"', [3, 3, 0, 0, 0, 0]), (b'^', [4, 2, 2, 2, 0, 0]), (b'(', [4, 1, 4, 0, 2, 1]),
    (b')', [4, 1, 2, 2, 3, 0]), (b'i', [4, 0, 4, 0, 4, 1]), (b'!', [4, 4, 2, 2, 1, 1]), (b'?', [4, 4, 3, 1, 2, 0]), (b'{', [4, 2, 6, 0, 2, 2]), (b'}', [5, 0, 3, 2, 4, 0]),
    (b']', [4, 2, 2, 2, 3, 2]), (b'c', [2, 1, 4, 2, 4, 2]), (b's', [2, 2, 6, 1, 3, 2]), (b'v', [2, 2, 4, 4, 4, 1]), (b'j', [0, 3, 0, 4, 5, 4]), (b'x', [2, 2, 4, 3, 3, 3]),
    (b'a', [2, 1, 3, 4, 4, 3]), (b'T', [7, 2, 4, 0, 4, 1]), (b'f', [4, 2, 7, 0, 4, 0]), (b'r', [2, 2, 6, 4, 4, 0]), (b'$', [5, 2, 3, 3, 4, 1]), (b'J', [1, 5, 2, 4, 4, 2]),
    (b'3', [4, 4, 2, 3, 4, 2]), (b'L', [6, 0, 4, 1, 4, 4]), (b'5', [8, 2, 0, 4, 4, 2]), (b'Y', [4, 4, 6, 1, 4, 1]), (b'2', [4, 4, 4, 1, 4, 3]), (b'9', [5, 4, 3, 4, 3, 1]),
    (b'S', [6, 2, 4, 2, 4, 2]), (b'p', [2, 2, 4, 4, 7, 2]), (b'q', [2, 2, 4, 4, 3, 5]), (b'y', [2, 2, 4, 4, 5, 4]), (b'6', [4, 1, 7, 3, 4, 2]), (b'F', [6, 4, 6, 2, 4, 0]),
    (b'G', [4, 3, 4, 3, 3, 4]), (b'b', [5, 0, 6, 4, 4, 3]), (b'd', [1, 4, 6, 4, 4, 3]), (b'k', [5, 2, 6, 3, 4, 3]), (b'8', [5, 4, 6, 3, 4, 2]), (b'Z', [5, 5, 3, 2, 4, 4]),
    (b'w', [2, 2, 8, 6, 4, 4]), (b'4', [4, 4, 7, 6, 1, 4]), (b'&', [4, 3, 7, 4, 4, 3]), (b'D', [6, 4, 4, 4, 4, 2]), (b'U', [4, 4, 4, 4, 4, 3]), (b'N', [7, 4, 6, 7, 3, 3]),
    (b'W', [4, 4, 8, 6, 4, 4]),
];
/// A letter never covers all of its place: with so much of 9 it is as light as it gets.
const FULL: u32 = 6;
const OWN: &str = include_str!("own_art.txt");
const DAY: u64 = 86_400;

/// A drawing or a painting, ready to be shown.
struct Drawn {
    columns: usize,
    cells: Vec<Cell>,
    colours: Vec<u32>,
    about: Vec<String>,
    photo: Option<Photo>,
}

pub async fn art(ctx: &Ctx, flags: Flags, words: Vec<Word>, input: Option<Input>) -> Res<Input> {
    let has = |c| flags.iter().any(|f| f.0 == c);
    // The time since the start alone would be much the same after each start, and there may be no clock.
    let (clock, since) = (ctx.now(|w| w.now()).await, ctx.port.borrow().now);
    let pick = mixed(if has('d') { clock / DAY } else { mixed(clock) ^ since });
    let drawn = match (words.first(), input) {
        (word, input) if words.len() > 1 || (word.is_some() || input.is_some()) && (has('d') || has('o')) => return Err(format!("art: {}", how_to("art"))),
        (Some(word), _) => {
            let data = fetch::bring(ctx, &word.text, MOST_FILE).await.map_err(|why| format!("art: {why}"))?;
            of_file(ctx, data).await?
        }
        (None, Some(mut input)) => {
            let mut data = Vec::new();
            while let Some(some) = input.next().await? {
                data.extend(some.bytes());
                if data.len() > MOST_FILE {
                    return Err(format!("art: at most {} can be shown", text::size(MOST_FILE as u64)));
                }
            }
            of_file(ctx, data).await?
        }
        (None, None) if has('o') => own(pick),
        (None, None) => match painting(ctx, pick).await {
            Ok(drawn) => drawn,
            Err(why) => {
                let mut drawn = own(pick);
                drawn.about.push(format!("One of Flyback's own, as the museum can't be asked: {why}"));
                drawn
            }
        },
    };
    let coloured = ctx.shown && !ctx.elsewhere && !has('p');
    let mut lines = if coloured { Vec::new() } else { drawn.lines() };
    if coloured {
        ctx.out(Out::Cells(Arc::new(drawn.on_screen(ctx))));
    }
    lines.extend(drawn.about.iter().map(|l| clean(l)).filter(|l| !l.is_empty()));
    Ok(say_all(lines))
}

/// Days follow each other, pictures shall not.
fn mixed(n: u64) -> u64 {
    let n = (n ^ n >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let n = (n ^ n >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    n ^ n >> 31
}

/// How many letters there are in a line, how many lines, and how much wider than high a letter is, in hundredths.
fn room(ctx: &Ctx) -> (usize, usize, usize) {
    let port = ctx.port.borrow();
    match port.terminal {
        // The bar and the status line take two of them.
        Some((columns, rows)) => (columns.clamp(20, 100), rows.saturating_sub(if port.dressed { 8 } else { 6 }).clamp(8, 40), 50),
        None if ctx.columns < 60 => (ctx.columns.clamp(20, 40), HEIGHT_LARGE, 83),
        None => (80, HEIGHT, 42),
    }
}

impl Drawn {
    /// With lines at the sides, so that a letter has the size that it usually has.
    fn on_screen(&self, ctx: &Ctx) -> Cells {
        let columns = room(ctx).0.max(self.columns);
        let rows = self.cells.len() / self.columns.max(1);
        let left = (columns - self.columns) / 2;
        let mut cells = vec![Cell { letter: ' ', ink: 0, paper: 0, underline: false, blink: false }; columns * rows];
        for (to, from) in cells.chunks_mut(columns).zip(self.cells.chunks(self.columns.max(1))) {
            to[left..left + from.len()].copy_from_slice(from);
        }
        Cells { columns, rows, cells, colours: self.colours.clone(), border: 0, letters: Letters::Ansi, cursor: None, status: Vec::new(), framed: false, open: false, photo: self.photo.as_ref().map(|p| Arc::new(Photo { left, ..p.clone() })) }
    }

    fn lines(&self) -> Vec<String> {
        self.cells.chunks(self.columns.max(1)).map(|row| row.iter().map(|c| c.letter).collect::<String>().trim_end().to_string()).collect()
    }
}

/// What the museum says about one of them, and where its picture is.
#[derive(Debug, PartialEq, Eq)]
struct Work {
    picture: String,
    about: Vec<String>,
}

/// How many there are, and the one that was asked for, if it is there and free.
fn work(answer: &[u8]) -> Res<(u64, Option<Work>)> {
    let bad = || "its answer can't be read".to_string();
    let answer = Json::parse(answer).ok_or_else(bad)?;
    let all = answer.get("info").and_then(|i| i.get("total")).and_then(Json::number).filter(|n| (0.0..1e9).contains(n)).ok_or_else(bad)? as u64;
    let Some(one) = answer.get("data").and_then(|d| d.list().first()) else { return Ok((all, None)) };
    let words = |name| one.get(name).and_then(Json::text).unwrap_or("").trim();
    // Only what is given away, and only from there: the answer has no say in where else we go.
    let picture = one.get("images").and_then(|i| i.get("web")).and_then(|w| w.get("url")).and_then(Json::text).unwrap_or("");
    let is_theirs = Url::parse(picture).is_ok_and(|u| u.secure && u.host.ends_with(MUSEUM));
    if words("share_license_status") != "CC0" || !is_theirs {
        return Ok((all, None));
    }
    let short = |text: &str| text::short(clean(text), 200);
    let by = one.get("creators").map(Json::list).unwrap_or_default().iter().take(3).filter_map(|c| {
        let who = c.get("description").and_then(Json::text)?;
        Some(match c.get("qualifier").and_then(Json::text) {
            Some(q) if !q.is_empty() => format!("{q} {who}"),
            _ => who.into(),
        })
    });
    let by = by.collect::<Vec<_>>().join(", ");
    let by = [by.as_str(), words("creation_date")].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(", ");
    let about = vec![short(words("title")), short(&by), short(&format!("The Cleveland Museum of Art, CC0: {}", words("url").trim_start_matches("https://")))];
    Ok((all, Some(Work { picture: picture.into(), about })))
}

async fn painting(ctx: &Ctx, pick: u64) -> Res<Drawn> {
    ctx.status("asking the museum".into());
    let mut at = pick % PAINTINGS;
    for _ in 0..4 {
        let (all, one) = work(&fetch::bring(ctx, &format!("{ASKS}{at}"), MOST_WORDS).await?)?;
        if let Some(one) = one {
            let data = fetch::bring(ctx, &one.picture, MOST_PICTURE).await?;
            let mut drawn = of_picture(ctx, data).await?;
            drawn.about = one.about;
            return Ok(drawn);
        }
        // Fewer than there were, or one that isn't free after all: the next.
        at = if at < all { at + 1 } else { pick } % all.max(1);
    }
    Err("it has nothing for today".into())
}

async fn of_file(ctx: &Ctx, data: Vec<u8>) -> Res<Drawn> {
    if look(&data).is_ok() { of_picture(ctx, data).await } else { of_text(ctx, &data).await }
}

async fn of_picture(ctx: &Ctx, data: Vec<u8>) -> Res<Drawn> {
    let fault = |why| format!("art: {why}");
    let mut decoder = Decoder::new(Arc::new(data), Goal::Screen, ROOM).map_err(fault)?;
    while !decoder.step() {
        pause().await;
    }
    let picture = decoder.finish().map_err(fault)?;
    let (columns, rows, wide) = room(ctx);
    let (columns, all) = averages(&picture, (columns, rows), wide).await;
    let (cells, colours) = letters(&all, columns).await;
    let about = if picture.damaged { vec!["The picture is damaged: not all of it is there".into()] } else { Vec::new() };
    let is_empty = picture.width == 0 || picture.height == 0 || picture.pixels.len() < picture.width * picture.height;
    let photo = if ctx.port.borrow().dressed && !is_empty { Some(photo(&picture, columns, cells.len() / columns).await) } else { None };
    Ok(Drawn { columns, cells, colours, about, photo })
}

/// The colours of the parts of the picture that each letter stands for, two beside each other and three rows of them. It is as large as there is room, and keeps
/// its shape. With it how many letters there are in a line.
async fn averages(p: &Picture, most: (usize, usize), wide: usize) -> (usize, Vec<[u8; 3]>) {
    if p.width == 0 || p.height == 0 || p.pixels.len() < p.width * p.height {
        return (1, vec![[0; 3]; 6]);
    }
    // In hundredths of a letter's height.
    let (w, h) = (p.head.width * p.head.pixel.0 as usize * 100, p.head.height * p.head.pixel.1 as usize * wide);
    let columns = (most.1 * w / h.max(1)).clamp(1, most.0);
    let rows = (columns * h).div_ceil(w.max(1)).clamp(1, most.1);
    let out = smaller(p, columns * 2, rows * 3).await;
    (columns, out)
}

/// A picture of so many parts beside each other and above each other, each with the mean of its dots.
async fn smaller(p: &Picture, columns: usize, rows: usize) -> Vec<[u8; 3]> {
    let part = |i: usize, all: usize, of: usize| {
        let from = (i * of / all).min(of - 1);
        from..((i + 1) * of / all).clamp(from + 1, of)
    };
    let mut out = Vec::with_capacity(columns * rows);
    for row in 0..rows {
        for column in 0..columns {
            let (mut sum, mut n) = ([0u32; 3], 0);
            for y in part(row, rows, p.height) {
                for pixel in &p.pixels[y * p.width..][part(column, columns, p.width)] {
                    (0..3).for_each(|c| sum[c] += pixel[c] as u32);
                    n += 1;
                }
            }
            out.push(sum.map(|s| (s / n) as u8));
        }
        pause().await;
    }
    out
}

/// The same for a terminal that can show more than letters.
async fn photo(p: &Picture, columns: usize, rows: usize) -> Photo {
    let (mut width, mut height) = (p.width, p.height);
    if width * height > Photo::MOST {
        width = (width * Photo::MOST / height).isqrt().clamp(1, p.width.min(Photo::MOST));
        height = (Photo::MOST / width).clamp(1, p.height);
    }
    let dots = smaller(p, width, height).await.into_flattened();
    let colour = |c: [u8; 3]| c.iter().fold(0, |all, c| all << 8 | *c as u32);
    let halves = smaller(p, columns, rows * 2).await;
    let halves = halves.chunks(2 * columns).flat_map(|two| (0..columns).map(|i| [colour(two[i]), colour(two[columns + i])])).collect();
    Photo { left: 0, columns, width, height, dots, halves }
}

fn light([r, g, b]: [u8; 3]) -> u32 {
    (r as u32 * 77 + g as u32 * 150 + b as u32 * 29) >> 8
}

/// The most frequent ones of these colours, black first, and which one each of them becomes.
fn palette(all: &[[u8; 3]]) -> (Vec<u32>, Vec<u8>) {
    let bin = |c: [u8; 3]| c.map(|c| c >> 3);
    let mut bins: BTreeMap<[u8; 3], usize> = BTreeMap::new();
    all.iter().for_each(|c| *bins.entry(bin(*c)).or_default() += 1);
    bins.remove(&[0; 3]);
    let mut often: Vec<([u8; 3], usize)> = bins.into_iter().collect();
    often.sort_by_key(|b| Reverse(b.1));
    often.truncate(255);
    let chosen: Vec<[u8; 3]> = core::iter::once([0; 3]).chain(often.into_iter().map(|b| b.0)).collect();
    let mut known: BTreeMap<[u8; 3], u8> = BTreeMap::new();
    let which = all.iter().map(|c| {
        let c = bin(*c);
        *known.entry(c).or_insert_with(|| {
            let far = |o: &[u8; 3]| (0..3).map(|i| (o[i] as i32 - c[i] as i32).pow(2)).sum::<i32>();
            chosen.iter().enumerate().min_by_key(|o| far(o.1)).map_or(0, |o| o.0 as u8)
        })
    });
    let which = which.collect();
    (chosen.iter().map(|c| c.iter().fold(0, |all, c| all << 8 | (*c as u32 * 255 / 31))).collect(), which)
}

/// The letter whose dots are where the picture is light, in its colour and on a dark one of it. Old paintings are dark: from the darkest to the lightest
/// everything is used.
async fn letters(all: &[[u8; 3]], columns: usize) -> (Vec<Cell>, Vec<u32>) {
    let mut lights: Vec<u32> = all.iter().map(|c| light(*c)).collect();
    lights.sort_unstable();
    let (low, high) = (lights[lights.len() / 50], lights[lights.len() - 1 - lights.len() / 50]);
    // One without anything dark keeps what it has.
    let low = low.min(high / 4);
    let span = (high - low).max(32);
    let (mut cells, mut both) = (Vec::with_capacity(all.len() / 6), Vec::with_capacity(all.len() / 3));
    for rows in all.chunks(columns * 6) {
        for column in 0..columns {
            let six = [0, 1, 2, 3, 4, 5].map(|i| rows.get(i / 2 * columns * 2 + column * 2 + i % 2).copied().unwrap_or([0; 3]));
            // 0 to 255, and 0 to what a letter can do.
            let lights = six.map(|c| {
                let l = (light(c).clamp(low, high) - low) * 255 / span;
                // What is dark on canvas is nothing at all on a TV set.
                (l + (l * 255).isqrt()) / 2
            });
            let wanted = lights.map(|l| (l * FULL * 16 / 255) as i32);
            let letter = SHAPES.iter().min_by_key(|s| (0..6).map(|i| (s.1[i] as i32 * 16 - wanted[i]).pow(2)).sum::<i32>()).map_or(b' ', |s| s.0) as char;
            let mean = |c: usize| six.iter().map(|s| s[c] as u32).sum::<u32>() / 6;
            let (colour, l) = ([mean(0), mean(1), mean(2)], lights.iter().sum::<u32>() / 6);
            // A letter covers only a part of its place, so its colour is a lighter one, and the place has some of it, too.
            let top = colour.iter().max().copied().unwrap_or(0).max(1);
            let to = |most: u32| colour.map(|c| (c * most / top) as u8);
            both.extend([to(110 + l * 145 / 255), to(l * 190 / 255)]);
            cells.push(Cell { letter, ink: 0, paper: 0, underline: false, blink: false });
        }
        pause().await;
    }
    let (colours, which) = palette(&both);
    for (cell, which) in cells.iter_mut().zip(which.chunks(2)) {
        (cell.ink, cell.paper) = (which[0], which[1]);
    }
    (cells, colours)
}

/// What such files say about themselves at their end (SAUCE): title, who has drawn it, and how wide it is.
struct Sauce {
    title: String,
    by: Vec<String>,
    columns: usize,
}

fn sauce(data: &[u8]) -> Option<Sauce> {
    let s = data.last_chunk::<128>().filter(|s| s.starts_with(b"SAUCE00"))?;
    let words = |from: usize, to: usize| {
        let mut t = Terminal::new(Kind::Ansi, 40, 1);
        t.feed(&s[from..to].iter().map(|b| if *b < 32 { b' ' } else { *b }).collect::<Vec<_>>());
        t.screen().cells().iter().map(|c| c.letter).collect::<String>().trim().to_string()
    };
    let by = [words(42, 62), words(62, 82)].into_iter().filter(|w| !w.is_empty()).collect();
    // Of kind 1 (letters) only.
    Some(Sauce { title: words(7, 42), by, columns: if s[94] == 1 { u16::from_le_bytes([s[96], s[97]]) as usize } else { 0 } })
}

/// A drawing for a terminal: that of a PC with 16 colours, or one of today.
async fn of_text(ctx: &Ctx, data: &[u8]) -> Res<Drawn> {
    let sauce = sauce(data);
    let end = data.iter().position(|b| *b == 0x1A).unwrap_or(data.len() - if sauce.is_some() { 128 } else { 0 });
    let data = &data[..end];
    if data.contains(&0) || data.is_empty() {
        return Err("art: it is neither a picture nor a drawing".into());
    }
    let kind = if str::from_utf8(data).is_ok_and(|t| !t.is_ascii()) { Kind::Xterm } else { Kind::Ansi };
    let wide = sauce.as_ref().map_or(0, |s| s.columns);
    let columns = if wide > 0 { wide } else { 80 }.min(WIDEST);
    let mut terminal = Terminal::new(kind, columns, LONGEST);
    let (mut rows, mut gone, mut before) = (Vec::new(), 0, 0);
    for line in data.split_inclusive(|b| *b == b'\n') {
        for piece in line.chunks(1 << 10) {
            for b in piece {
                if *b == b'\n' && before != b'\r' {
                    terminal.feed(b"\r");
                }
                terminal.feed(&[*b]);
                before = *b;
            }
            for row in terminal.take_gone() {
                gone += 1;
                if rows.len() < LONGEST {
                    rows.push(row);
                }
            }
            pause().await;
        }
    }
    let screen = terminal.screen();
    rows.extend(screen.cells().chunks(columns).map(<[_]>::to_vec));
    let is_empty = |c: &flyback_tty::Cell| matches!(c.letter, ' ' | '\0') && c.paper == 0;
    while rows.last().is_some_and(|r| r.iter().all(is_empty)) {
        rows.pop();
    }
    let all = rows.len().max(gone);
    rows.truncate(LONGEST);
    // As wide as the drawing, and no wider than the screen.
    let used = rows.iter().filter_map(|r| r.iter().rposition(|c| !is_empty(c))).max().map_or(0, |c| c + 1);
    if used == 0 {
        return Err("art: there is nothing to be seen in it".into());
    }
    let most = if ctx.port.borrow().terminal.is_some() { room(ctx).0 } else { WIDEST };
    let shown = used.min(most);
    let empty = Cell { letter: ' ', ink: 0, paper: 0, underline: false, blink: false };
    let cells = rows.iter().flat_map(|r| (0..shown).map(|i| r.get(i).map_or(empty, |c| Cell { letter: if c.letter == '\0' { ' ' } else { c.letter }, ink: c.ink, paper: c.paper, underline: c.underline, blink: c.blink }))).collect();
    let mut about = sauce.map_or(Vec::new(), |s| vec![s.title, if s.by.is_empty() { String::new() } else { format!("by {}", s.by.join(", ")) }]);
    if all > LONGEST {
        about.push(format!("Its first {LONGEST} lines: less shows all of a text"));
    }
    if used > shown {
        about.push(format!("It is {used} letters wide, and only {shown} fit"));
    }
    Ok(Drawn { columns: shown, cells, colours: terminal.colours(), about, photo: None })
}

/// The ones that are always there. All of them are drawn for Flyback.
fn own(pick: u64) -> Drawn {
    const NAMES: [(&str, u32); 9] = [("white", 0xE8E8E8), ("dim", 0x808080), ("red", 0xE04030), ("orange", 0xE09030), ("yellow", 0xF8E060), ("green", 0x50C050), ("cyan", 0x60D0E0), ("blue", 0x5080F0), ("pink", 0xF080B0)];
    let all: Vec<&str> = OWN.trim_start_matches("= ").split("\n= ").collect();
    let mut lines = all[(pick % all.len() as u64) as usize].lines();
    let title = lines.next().unwrap_or("");
    let map = lines.next().unwrap_or("").trim_start_matches(": ");
    let ink = |name: &str| NAMES.iter().position(|n| n.0 == name).unwrap_or(0) as u8 + 1;
    let (usual, some) = map.split_once("; ").unwrap_or((map, ""));
    let usual = ink(usual.trim_start_matches("default "));
    let some: Vec<(char, u8)> = some.split(' ').filter_map(|w| { let mut c = w.chars(); Some((c.next()?, ink(c.as_str().strip_prefix('=')?))) }).collect();
    let rows: Vec<&str> = lines.collect();
    let columns = rows.iter().map(|r| r.len()).max().unwrap_or(0).max(1);
    let cells = rows.iter().flat_map(|r| r.chars().chain(core::iter::repeat(' ')).take(columns)).map(|letter| {
        Cell { letter, ink: some.iter().find(|s| s.0 == letter).map_or(usual, |s| s.1), paper: 0, underline: false, blink: false }
    });
    Drawn { columns, cells: cells.collect(), colours: core::iter::once(0).chain(NAMES.map(|n| n.1)).collect(), about: vec![title.into(), "Drawn for Flyback (GPL-3.0)".into()], photo: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_ones_fit_everywhere() {
        let mut titles: Vec<String> = (0..7).map(|n| {
            let d = own(n);
            assert!(d.columns <= 40 && d.cells.len() / d.columns <= HEIGHT && d.cells.len() / d.columns >= 12, "{}: {} x {}", d.about[0], d.columns, d.cells.len() / d.columns);
            assert!(d.cells.iter().all(|c| (' '..='~').contains(&c.letter) && c.ink < 10 && c.ink > 0), "{}", d.about[0]);
            d.about[0].clone()
        }).collect();
        titles.sort();
        titles.dedup();
        assert_eq!((titles.len(), own(7).about), (7, own(0).about));
    }

    #[test]
    fn what_the_museum_says() {
        let good = r#"{"info":{"total":922},"data":[{"share_license_status":"CC0","title":"A Mill","creation_date":"1640s","url":"https://clevelandart.org/art/1.1",
            "images":{"web":{"url":"https://openaccess-cdn.clevelandart.org/1.1/1.1_web.jpg"}},"creators":[{"description":"Somebody (Dutch, 1600\u20131650)","qualifier":"follower of"},{"description":"Kim","qualifier":null}]}]}"#;
        let (all, one) = work(good.as_bytes()).unwrap();
        let one = one.unwrap();
        assert_eq!((all, one.picture.as_str()), (922, "https://openaccess-cdn.clevelandart.org/1.1/1.1_web.jpg"));
        assert_eq!(one.about, ["A Mill", "follower of Somebody (Dutch, 1600–1650), Kim, 1640s", "The Cleveland Museum of Art, CC0: clevelandart.org/art/1.1"]);
        // Not free, or somewhere else: not this one.
        for (from, to) in [("CC0", "Copyrighted"), ("https://openaccess-cdn.clevelandart.org", "http://openaccess-cdn.clevelandart.org"), ("openaccess-cdn.clevelandart.org", "192.168.1.1"), ("cdn.clevelandart.org", "cdn.clevelandart.org.example"),
            ("openaccess-cdn.clevelandart.org", "evilclevelandart.org"), ("\"web\"", "\"web2\"")] {
            assert_eq!(work(good.replacen(from, to, 1).as_bytes()), Ok((922, None)), "{to}");
        }
        assert_eq!(work(br#"{"info":{"total":3},"data":[]}"#), Ok((3, None)));
        for bad in ["", "{}", "<html>", r#"{"info":{"total":-1}}"#, r#"{"info":{"total":1e300}}"#, &good[..300]] {
            assert!(work(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    /// Whatever is only one thing after the other is done at once.
    fn now<T>(work: impl Future<Output = T>) -> T {
        let mut work = core::pin::pin!(work);
        let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
        loop {
            if let core::task::Poll::Ready(done) = work.as_mut().poll(&mut cx) {
                return done;
            }
        }
    }

    #[test]
    fn colours_that_are_there() {
        let (colours, which) = palette(&[[0; 3], [250, 1, 1], [255, 0, 0], [0, 0, 255], [0; 3]]);
        assert_eq!((colours, which), (vec![0, 0xFF0000, 0x0000FF], vec![0, 1, 1, 2, 0]));
        let many: Vec<[u8; 3]> = (0..=255u8).flat_map(|r| (0..=255).step_by(8).map(move |g| [r, g, r ^ g])).collect();
        let (colours, which) = palette(&many);
        assert!(colours.len() == 256 && which.len() == many.len());
    }

    #[test]
    fn letters_have_the_shape() {
        let (cells, colours) = now(letters(&[[0; 3]; 60], 2));
        assert!(cells.len() == 10 && cells.iter().all(|c| c.letter == ' ' && (c.ink as usize) < colours.len()) && colours.len() < 4);
        let (o, w) = ([0; 3], [255; 3]);
        // Two rows of two: above, left; all, nothing.
        let (cells, _) = now(letters(&[w, w, w, o, o, o, w, o, o, o, w, o, w, w, o, o, w, w, o, o, w, w, o, o], 2));
        let said: String = cells.iter().map(|c| c.letter).collect();
        assert!(["\"", "'", "^"].contains(&&said[..1]) && said[1..2] != *" " && "#MNW".contains(&said[2..3]) && &said[3..] == " ", "{said}");
        // More rows than letters, and the other way round: nothing but odd.
        for (n, columns) in [(1, 1), (5, 1), (7, 3), (6, 100)] {
            now(letters(&vec![w; n], columns));
        }
    }
}
