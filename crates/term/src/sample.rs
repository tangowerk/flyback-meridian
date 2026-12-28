//! Made-up transcripts, for looking at the screen without a shell: examples/render.rs and the kernel's feature `home-test`.

use alloc::{format, string::String, sync::Arc, vec, vec::Vec};
use luneo_beam_home::{Block, Icon, Ink, Item, Line, Page, Part, Picture, Place, Row, Span, Transcript};

pub const NAMES: [&str; 7] = ["files", "guest", "states", "fresh", "machine", "editor", "long"];

pub fn transcript(name: &str) -> Transcript {
    let mut t = Transcript { folder: "~".into(), version: 1, ..Transcript::default() };
    match name {
        "files" => {
            t.blocks = vec![
                block("ls games", vec![Part::Items { items: vec![
                    item("Lanterns", "", Icon::Game), item("Lighthouse Keeper", "", Icon::Game), item("demos", "", Icon::Folder), item("Orbit", "", Icon::Game), item("my-ship", "", Icon::Game), item("notes.txt", "", Icon::File),
                ], large: true }]),
                block("ls -l games | sort size | head 3", vec![Part::Text(vec![
                    line("lanterns.d64    171K   today"), line("orbit.d64       171K   today"), line("maze.crt         80K   yesterday"),
                ])]),
                block("volume", vec![Part::Slider { name: "volume".into(), value: 66, min: 0, max: 100 }]),
                block("rm maze.crt", vec![Part::Text(vec![vec![span(Ink::Bright, "Really delete?")]]), Part::Buttons(vec!["Yes".into(), "No".into()])]),
            ];
            t.focus = Some(Place { block: 0, part: 0, choice: 4 });
        }
        "guest" => {
            t.blocks = vec![
                block("run lanterns.crt", vec![Part::Guest { title: "lanterns.crt".into(), still: Some(Arc::new(picture(1))), lines: vec![vec![span(Ink::Dim, "C64, frozen. Enter goes on.")]] }]),
                block("run ball", vec![Part::Guest {
                    title: "ball".into(), still: None,
                    lines: vec![line("runs in its line"), line("50 pictures/s"), line(""), vec![span(Ink::Dim, "Enter  fill the screen")], vec![span(Ink::Dim, "Back   to the shell")], vec![span(Ink::Dim, "Stop   freeze it")]],
                }]),
                block("ball.speed", vec![Part::Slider { name: "ball.speed".into(), value: 3, min: 0, max: 7 }]),
            ];
            (t.typing, t.cursor, t.hint) = ("run or".into(), 6, "bit.d64".into());
        }
        "states" => {
            let state = |i: usize, name: &str, note: &str| Item { name: name.into(), note: note.into(), icon: Icon::Game, picture: Some(Arc::new(picture(i))) };
            let memory = |at: &str, bytes: &str, text: &str| vec![span(Ink::Dim, at), span(Ink::Normal, bytes), span(Ink::Bright, text)];
            t.blocks = vec![
                block("ls /c64", vec![Part::Items { items: ["cpu", "disk", "memory", "sound", "states", "video"].map(|n| item(n, "", Icon::Folder)).into(), large: false }]),
                block("ls /c64/disk", vec![Part::Items { items: vec![item("intro.prg", "12", Icon::File), item("game.prg", "148", Icon::File), item("scores.seq", "1", Icon::File)], large: false }]),
                block("cp /c64/disk/scores.seq ~/saves", vec![Part::Text(vec![line("1 file")])]),
                block("hex /c64/memory | from $0400 | head 2", vec![Part::Text(vec![
                    memory("0400  ", "13 03 0f 12 05 20 30 30  34 32 30 30 20 20 20 20  ", "SCORE 004200"),
                    memory("0410  ", "20 20 0c 09 16 05 13 20  33 20 20 20 20 20 20 20  ", "  LIVES 3"),
                ])]),
                block("ls /c64/states", vec![Part::Items { items: vec![state(1, "today 21:40", "level 3"), state(2, "today 20:15", ""), state(3, "yesterday", "")], large: true }]),
            ];
            t.focus = Some(Place { block: 4, part: 0, choice: 1 });
        }
        "fresh" => {
            t.blocks = vec![
                Block { parts: vec![Part::Text(vec![line("Lighthouse Keeper was still running. Go on?")]), Part::Buttons(vec!["Go on".into(), "Not now".into()])], ..Block::default() },
                Block { busy: true, ..block("cp /games/c64 /usb", vec![Part::Text(vec![line("12 of 40 files")])]) },
            ];
        }
        "machine" => {
            t.blocks = vec![
                block("ls /", vec![Part::Items { items: vec![item("games", "", Icon::Folder), item("c64", "runs", Icon::Machine), item("volume", "66", Icon::Value), item("Straße.txt", "2K", Icon::File)], large: true }]),
                block("set", vec![
                    Part::Slider { name: "volume".into(), value: 66, min: 0, max: 100 }, Part::Slider { name: "brightness".into(), value: -20, min: -50, max: 50 }, Part::Slider { name: "width".into(), value: 100, min: 90, max: 110 },
                ]),
                block("cat größe.txt", vec![Part::Text(vec![
                    line("Übung für Ärger, Öl & Straße: 5 € – 20° …"),
                    line("Every line that is longer than the screen is wide goes on in the next one, and it is parted between two words, not in the middle of one."),
                    vec![span(Ink::Dim, "dim "), span(Ink::Normal, "normal "), span(Ink::Bright, "bright")],
                ])]),
            ];
            t.focus = Some(Place { block: 1, part: 1, choice: 0 });
        }
        "editor" => {
            let keys = |all: &[(&str, &str)]| all.iter().flat_map(|(key, what)| [span(Ink::Normal, key), span(Ink::Dim, what)]).collect::<Line>();
            let written = |rows: &[&[(Ink, &str)]], numbers| rows.iter().enumerate().map(|(i, r)| Row { number: i + numbers, line: r.iter().map(|(ink, text)| span(*ink, text)).collect(), ..Row::default() }).collect::<Vec<_>>();
            let (n, b, d) = (Ink::Normal, Ink::Bright, Ink::Dim);
            let mut open = written(&[
                &[(d, "# Copies every state of today.")], &[(b, "for"), (n, " f "), (b, "in"), (n, " /c64/states/*; "), (b, "do")], &[(n, "  cp "), (b, "\"$f\""), (n, " ~/saves")], &[(b, "done")], &[(n, "echo "), (b, "\"Übung für später\"")], &[],
            ], 97);
            open.push(Row::default());
            open[2].marked = 2..9;
            open[4].cut = (false, true);
            let mut status = vec![span(b, "keep.sh"), span(n, "  changed           ")];
            status.extend(keys(&[("Ctrl+S", " save  "), ("Ctrl+F", " find  "), ("Esc", " leave      99:10")]));
            let closed = Page { rows: written(&[&[(n, "milk")], &[(n, "bread")]], 1), status: vec![[vec![span(n, "list.txt"), span(d, "  2 lines  ")], keys(&[("Enter", " opens it")])].concat()], ..Page::default() };
            t.blocks = vec![
                block("edit list.txt", vec![Part::Page(closed)]),
                block("edit keep.sh", vec![Part::Page(Page { rows: open, numbers: 3, status: vec![status], cursor: Some((2, 9)), open: true })]),
            ];
            t.focus = Some(Place { block: 1, part: 0, choice: 0 });
        }
        _ => {
            t.blocks = (0..40).map(|i| block(&format!("cat {i}.txt"), vec![Part::Text((0..1 + i % 5).map(|n| line(&format!("{i}.{n}  The quick brown fox jumps over the lazy dog"))).collect())])).collect();
            (t.typing, t.cursor) = ("echo ready".into(), 4);
        }
    }
    t
}

fn block(typed: &str, parts: Vec<Part>) -> Block {
    Block { folder: "~".into(), typed: Some(typed.into()), parts, busy: false }
}

fn span(ink: Ink, text: &str) -> Span {
    Span { ink, text: String::from(text) }
}

fn line(text: &str) -> Line {
    vec![span(Ink::Normal, text)]
}

fn item(name: &str, note: &str, icon: Icon) -> Item {
    Item { name: name.into(), note: note.into(), icon, picture: None }
}

/// A picture like that of a game. 0: a ball over hills, larger.
pub fn picture(n: usize) -> Picture {
    let (w, h) = if n == 0 { (384, 272) } else { (96, 68) };
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let far = y * 255 / h as i32;
            pixels.push(if n == 0 {
                let (dx, dy, r) = (x - 130, y - 110, 62);
                let wave = |x: i32, long: i32| { let p = x.rem_euclid(long) * 2 - long; long * long / 4 - p * p / 4 };
                let hill = 14 + wave(x, 90) * 26 / 2025 + wave(x + 30, 37) * 8 / 342;
                if dx * dx + dy * dy < r * r {
                    let z = (r * r - dx * dx - dy * dy).isqrt();
                    // Tiles that get narrower towards the edge.
                    let (u, v) = ((dx * 100 / (z + r) + 200) / 25, (dy * 100 / (z + r) + 200) / 25);
                    let light = (110 + (z * 2 - dx - dy) * 145 / 150).clamp(60, 255);
                    let (r, g, b) = if (u + v) % 2 == 0 { (240, 70, 60) } else { (250, 240, 230) };
                    rgb(r * light / 255, g * light / 255, b * light / 255)
                } else if y > h as i32 - hill {
                    0x24_143F
                } else {
                    rgb(40 + far * 200 / 255, 20 + far * 90 / 255, 90 + far * 20 / 255)
                }
            } else {
                let at = 10 + 17 * n as i32;
                match (x, y) {
                    _ if y > 52 => 0x8A_5A2A,
                    _ if y > 49 => 0x50_A040,
                    _ if (at..at + 5).contains(&x) && y > 36 => 0xF4_C08A,
                    _ if (14..30).contains(&x) && (10..15).contains(&y) || (60..78).contains(&x) && (17..22).contains(&y) => 0xFF_FFFF,
                    _ => 0x70_70E8,
                }
            });
        }
    }
    Picture { width: w, height: h, pixels }
}

fn rgb(r: i32, g: i32, b: i32) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}
