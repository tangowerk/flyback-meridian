//! Made-up transcripts, for looking at the screen without a shell: examples/render.rs and the kernel's feature `home-test`.

use alloc::{format, string::String, sync::Arc, vec, vec::Vec};
use luneo_beam_home::{Bar, Block, Cell, Cells, Ink, Item, Letters, Line, Page, Part, Picture, Place, Point, Row, Span, Transcript};
use luneo_beam_home::bar::{Entry, Hanging, Kind};

pub const NAMES: [&str; 15] = ["files", "guest", "menu", "program", "view", "called", "states", "fresh", "machine", "editor", "vi", "long", "pc", "c64", "marked"];

pub fn transcript(name: &str) -> Transcript {
    let program = matches!(name, "guest" | "program" | "machine").then_some("lanterns.crt");
    let mut t = Transcript { folder: "~".into(), version: 1, bar: bar(program), ..Transcript::default() };
    match name {
        "files" => {
            t.blocks = vec![
                block("ls games", vec![Part::Items(vec![
                    item("Lanterns", "", false), item("Lighthouse Keeper", "", false), item("demos", "", true), item("Orbit", "", false), item("my-ship", "", false), item("notes.txt", "", false),
                ])]),
                block("ls -l games | sort size | head 3", vec![Part::Text(vec![
                    line("lanterns.d64    171K   today"), line("orbit.d64       171K   today"), line("maze.crt         80K   yesterday"),
                ])]),
                block("volume", vec![Part::Slider { name: "volume".into(), value: 66, min: 0, max: 100 }]),
                block("rm maze.crt", vec![Part::Text(vec![vec![span(Ink::Bright, "Really delete?")]]), Part::Buttons(vec!["Yes".into(), "No".into()])]),
            ];
            t.focus = Some(Place { block: 0, part: 0, choice: 4 });
        }
        "marked" => {
            t = transcript("files");
            t.focus = None;
            t.typing = "for i in 1 2 3; do\n  echo $i\ndone".into();
            t.cursor = t.typing.chars().count();
            t.marked = Some((Point { block: 0, part: 1, line: 3, at: 3 }, Point { block: 1, part: 1, line: 2, at: 8 }));
        }
        "menu" => {
            t = transcript("files");
            t.bar.open = Some(hanging(1, 2, &[
                ("-my-ship", ""), ("Open", "Enter"), ("Go there", ""), ("Take name", ""), ("", ""), ("List folder", ""), ("Up one folder", ""), ("Home folder", ""),
            ]));
        }
        "program" => {
            t = transcript("guest");
            t.bar.open = Some(hanging(5, 0, &[
                ("Go on", "Enter"), ("Save state...", ""), ("Load state...", ""), ("Joystick in port 2", ""), ("Reset...", ""), ("End game", ""), ("", ""), ("Fast forward", "Alt+End"), ("Back 10 seconds", "Alt+PgUp"), ("", ""), ("Disks...", ""), ("Machine, settings...", ""), ("List states", ""),
            ]));
        }
        "view" => {
            t = transcript("states");
            t.bar.open = Some(hanging(3, 4, &[("40 columns", ""), ("+80 columns", ""), ("", ""), ("Mode...", ""), ("Geometry...", ""), ("Shape...", ""), ("Effects...", ""), ("Test images...", "")]));
        }
        "called" => {
            t = transcript("vi");
            t.bar.called = true;
            t.bar.open = Some(hanging(2, 9, &[("-vi has keys of its own", "")]));
        }
        "guest" => {
            t.blocks = vec![
                block("run lanterns.crt", vec![Part::Guest { title: "lanterns.crt".into(), still: Some(Arc::new(picture(1))), lines: vec![] }]),
                block("run ball", vec![Part::Guest {
                    title: "ball".into(), still: None, lines: vec![],
                }]),
                block("ball.speed", vec![Part::Slider { name: "ball.speed".into(), value: 3, min: 0, max: 7 }]),
            ];
            (t.typing, t.cursor, t.hint) = ("run or".into(), 6, "bit.d64".into());
        }
        "states" => {
            let memory = |at: &str, bytes: &str, text: &str| vec![span(Ink::Dim, at), span(Ink::Normal, bytes), span(Ink::Bright, text)];
            t.blocks = vec![
                block("ls /c64", vec![Part::Items(["cpu", "disk", "memory", "sound", "states", "video"].map(|n| item(n, "", true)).into())]),
                block("ls /c64/disk", vec![Part::Items(vec![item("intro.prg", "12", false), item("game.prg", "148", false), item("scores.seq", "1", false)])]),
                block("cp /c64/disk/scores.seq ~/saves", vec![Part::Text(vec![line("1 file")])]),
                block("hex /c64/memory | from $0400 | head 2", vec![Part::Text(vec![
                    memory("0400  ", "13 03 0f 12 05 20 30 30  34 32 30 30 20 20 20 20  ", "SCORE 004200"),
                    memory("0410  ", "20 20 0c 09 16 05 13 20  33 20 20 20 20 20 20 20  ", "  LIVES 3"),
                ])]),
                block("ls /c64/states", vec![Part::Items(vec![item("last, today 21:40", "2h", false), item("1, today 20:15", "4h", false), item("2, yesterday", "1d", false)])]),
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
                block("ls /", vec![Part::Items(vec![item("games", "", true), item("c64", "runs", false), item("volume", "66", false), item("Straße.txt", "2K", false)])]),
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
            t.blocks = vec![
                block("edit list.txt", vec![]),
                block("edit keep.sh", vec![Part::Page(Page { rows: open, numbers: 3, status: vec![status], cursor: Some((2, 9)), ..Page::default() })]),
            ];
            t.focus = Some(Place { block: 1, part: 0, choice: 0 });
        }
        "vi" => {
            t = transcript("editor");
            t.focus = Some(Place { block: 1, part: 0, choice: 0 });
            if let Part::Page(page) = &mut t.blocks[1].parts[0] {
                page.rows.pop();
                page.rows.resize(21, Row { line: vec![span(Ink::Dim, "~")], ..Row::default() });
                page.status = vec![vec![span(Ink::Bright, "keep.sh"), span(Ink::Normal, "  changed"), span(Ink::Dim, "  insert    "), span(Ink::Normal, "Esc"), span(Ink::Dim, " commands   99:10")]];
                page.whole = true;
            }
        }
        "pc" => {
            t.blocks = vec![block("telnet bbs.example", vec![Part::Cells(Arc::new(pc()))])];
            t.focus = Some(Place { block: 0, part: 0, choice: 0 });
        }
        "c64" => {
            t.blocks = vec![block("telnet c64.example", vec![Part::Cells(Arc::new(c64()))]), block("echo that was it", vec![Part::Text(vec![line("that was it")])])];
        }
        _ => {
            t.blocks = (0..40).map(|i| block(&format!("cat {i}.txt"), vec![Part::Text((0..1 + i % 5).map(|n| line(&format!("{i}.{n}  The quick brown fox jumps over the lazy dog"))).collect())])).collect();
            (t.typing, t.cursor) = ("echo ready".into(), 4);
        }
    }
    t
}

/// A board of the nineties, with every letter of the PC.
fn pc() -> Cells {
    let colours = vec![0, 0xAA0000, 0x00AA00, 0xAA5500, 0x0000AA, 0xAA00AA, 0x00AAAA, 0xAAAAAA, 0x555555, 0xFF5555, 0x55FF55, 0xFFFF55, 0x5555FF, 0xFF55FF, 0x55FFFF, 0xFFFFFF];
    let mut c = Cells { columns: 80, rows: 25, colours, cursor: Some((23, 17)), open: true, ..Cells::default() };
    c.cells = vec![Cell { letter: ' ', ink: 7, paper: 0, underline: false, blink: false }; 2000];
    c.status = vec![vec![span(Ink::Normal, "bbs.example"), span(Ink::Dim, "  2:41   Ctrl+] leaves")]];
    let mut put = |row: usize, column: usize, ink: u8, paper: u8, text: &str| for (i, letter) in text.chars().enumerate() {
        c.cells[row * 80 + column + i] = Cell { letter, ink, paper, underline: text.starts_with("Under"), blink: text.starts_with("New") };
    };
    for column in 0..80 {
        put(0, column, 4, 1 + (column / 10) as u8 % 6, ["█", "▓", "▒", "░", " "][column % 10 / 2]);
    }
    put(2, 4, 14, 4, "╔══════════════╦═══════════════╗");
    put(3, 4, 14, 4, "║ Lighthouse   ║  0 1 2 3 4 5  ║");
    put(4, 4, 14, 4, "╠══════════════╬═══════════════╣");
    put(5, 4, 14, 4, "║ ▄▀▄ ▐█▌ ▀▄▀  ║ ■ ≡ ≈ ± √ ∞ π ║");
    put(6, 4, 14, 4, "╚══════════════╩═══════════════╝");
    for (i, text) in ["┌─┬─┐ ╒═╤═╕ ╓─╥─╖ ╭───╮", "│ │ │ │ │ │ ║ ║ ║ │ ▲ │", "├─┼─┤ ╞═╪═╡ ╟─╫─╢ │◄♦►│", "└─┴─┘ ╘═╧═╛ ╙─╨─╜ ╰───╯"].into_iter().enumerate() {
        put(2 + i, 44, 10 + i as u8, 0, text);
    }
    put(8, 4, 15, 0, "The quick brown fox jumps over the lazy dog. 0123456789 !\"#$%&'()*+,-./:;?");
    put(9, 4, 7, 0, "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈");
    put(10, 4, 7, 0, "°∙·√ⁿ²■☺☻♥♦♣♠•◘○◙♂♀♪♫☼►◄↕‼¶§▬↨↑↓→←∟↔▲▼⌂ ⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏");
    put(12, 4, 11, 0, "Underlined");
    put(12, 20, 9, 0, "New messages: 3");
    for ink in 0..16 {
        put(14, 4 + ink * 4, ink as u8, 0, "████");
        put(15, 4 + ink * 4, 15 - ink as u8, ink as u8 % 8, " Aa ");
    }
    put(23, 4, 7, 0, "Your choice:");
    c
}

fn c64() -> Cells {
    let colours = vec![0, 0xFFFFFF, 0x9F4E44, 0x6ABFC6, 0xA057A3, 0x5CAB5E, 0x50459B, 0xC9D487, 0xA1683C, 0x6D5412, 0xCB7E75, 0x626262, 0x898989, 0x9AE29B, 0x887ECB, 0xADADAD];
    let mut c = Cells { columns: 40, rows: 25, colours, border: 0x887ECB, letters: Letters::Petscii, ..Cells::default() };
    c.cells = vec![Cell { letter: ' ', ink: 14, paper: 6, underline: false, blink: false }; 1000];
    let title = "    **** COMMODORE 64 BASIC V2 ****";
    for (i, l) in title.bytes().enumerate() {
        c.cells[40 + i].letter = if l >= b'@' { l - b'@' } else { l } as char;
    }
    // Both sets, and the reversed ones.
    for n in 0..512usize {
        let (row, column) = (4 + n / 32, 4 + n % 32);
        c.cells[row * 40 + column] = Cell { letter: char::from_u32(n as u32).unwrap_or(' '), ink: if n < 256 { 14 } else { 7 }, ..c.cells[0] };
    }
    c
}

pub fn bar(program: Option<&str>) -> Bar {
    let titles = ["Beam", "File", "Edit", "View", "Apps"].into_iter().chain(program).map(String::from).collect();
    Bar { titles, program: program.is_some(), clock: "18:52".into(), ..Bar::default() }
}

/// `-`: dim, `+`: this one holds, nothing: a line.
fn hanging(title: usize, mark: usize, all: &[(&str, &str)]) -> Hanging {
    let entry = |(name, note): &(&str, &str)| {
        let kind = if name.is_empty() { Kind::Rule } else if name.starts_with('-') { Kind::Dim } else { Kind::Choice };
        Entry { name: name.trim_start_matches(['-', '+']).into(), note: String::from(*note), kind, is_on: name.starts_with('+') }
    };
    Hanging { title, entries: all.iter().map(entry).collect(), mark: Some(mark) }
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

fn item(name: &str, note: &str, is_folder: bool) -> Item {
    Item { name: name.into(), note: note.into(), is_folder }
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
