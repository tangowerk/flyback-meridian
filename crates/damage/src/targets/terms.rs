//! What a terminal shows, whoever sends it: escape sequences, Telnet, and files over the line.

use super::{Input, KB, MB, pieces};
use crate::Target;
use flyback_home::{Block, Cells, Letters, Part, Transcript};
use flyback_tty::telnet::Telnet;
use flyback_tty::transfer::{Ear, File, News, Protocol, Transfer};
use flyback_tty::{Held, Key, Kind, Mouse, MouseAct, MouseButton, Terminal};

pub const ALL: &[Target] = &[
    Target { name: "terminal", seeds: sequences, run: terminal, longest: 4 * KB, memory: 8 * MB, cases: 4000 },
    Target { name: "telnet", seeds: options, run: telnet, longest: 4 * KB, memory: MB, cases: 6000 },
    Target { name: "transfer", seeds: transfers, run: transfer, longest: 8 * KB, memory: MB, cases: 4000 },
    Target { name: "cells", seeds: cells, run: cell, longest: 2 * KB, memory: 16 * MB, cases: 100 },
];

fn sequences() -> Vec<Vec<u8>> {
    let all: [&[u8]; 8] = [
        b"\x01\x50\x18Hello\r\n\x1b[1;31mred\x1b[0m\x1b[5;10H\x1b[2J\x1b[3A\x1b[4B\x1b[K\x1b[1K\x1b[s\x1b[u\x1b[6n\x1b[c\x07",
        b"\x01\x14\x05\x1b[2;4r\x1b[L\x1b[2M\x1b[3P\x1b[4@\x1b[5X\x1b[S\x1b[T\x1b[?25l\x1b[?1049h\x1b[?1000h\x1b[?1006h\x1b[?2004h\x1b[?1049l\x1b7\x1b8\x1bM\x1bD\x1bE\x1bc",
        b"\x01\x50\x18\x1b[38;5;196m\x1b[48;2;1;2;3m\x1b[38:2::4:5:6mx\x1b]0;a title\x07\x1b]4;1;?\x1b\\\x1bP$qm\x1b\\\x1b(0lqqk\x1b(B\x1b[4h\x1b[20h\x1b[!p\x1b[>c\x1b[18t",
        b"\x00\x50\x19\xc9\xcd\xbb\x1b[1;5;33;44m\xdb\xdb\x1b[=7h\x1b[0;0H\x1b[M\x0ex\x1b[2 q",
        b"\x02\x28\x19\x93\x05HELLO\x12\x92\x0e\x8e\x11\x1d\x91\x9d\x94\x14\x0d\x8d\x1c",
        b"\x03\x50\x18\x9b1;33m\x9b2;3Hx\x9b0 p\x1b[20h\x9bK\x0c",
        "\x01\x50\x18ä€漢字😀e\u{301}\u{200d}\u{fe0f}\x1b[3b\t\x1bH\x1b[3g\t\x1b[2Z\x1b[5G\x1b[7d\x1b[10e".as_bytes(),
        b"\x01\x01\x01wide\x1b[999999999;99999999999H\x1b[4294967296A\x1b[65536@\x1b[;;;;;;;;;;;;;;;;;;;;;;m\x1b[2;1r",
    ];
    all.map(<[u8]>::to_vec).to_vec()
}

const KINDS: [Kind; 4] = [Kind::Ansi, Kind::Xterm, Kind::Petscii, Kind::Amiga];

/// Kind, columns and rows; then what comes. The byte 0xF7, which nothing else needs, and the one behind it are something that is done here.
fn terminal(data: &[u8]) {
    let mut input = Input(data);
    let mut t = Terminal::new(KINDS[input.byte() as usize % 4], input.byte().into(), input.byte().into());
    let mut parts = input.0.split(|b| *b == 0xF7);
    t.feed(parts.next().unwrap_or_default());
    for part in parts.take(100) {
        let (what, rest) = part.split_first().unwrap_or((&0, &[]));
        match what % 8 {
            0 => t.resize(rest.first().copied().unwrap_or(1).into(), rest.get(1).copied().unwrap_or(1).into()),
            1 => _ = t.key(Key::Up, Held::default()),
            2 => _ = t.paste(&String::from_utf8_lossy(rest)),
            3 if t.wants_mouse() => _ = t.mouse(Mouse { act: MouseAct::Down(MouseButton::Left), row: 3, column: 200, held: Held::default() }),
            4 => _ = (t.title().map(|t| assert!(t.len() < 5000)), t.has_rung()),
            _ => _ = t.answers(),
        }
        t.feed(rest);
    }
    assert!(t.answers().len() <= data.len() * 40 + 100);
    let (columns, rows) = (t.screen().columns(), t.screen().rows());
    let (row, column) = t.place();
    assert!(row < rows && column <= columns && rows * columns <= 256 * 256, "{row}/{rows} {column}/{columns}");
    assert_eq!(t.screen().cells().len(), rows * columns);
}

fn options() -> Vec<Vec<u8>> {
    vec![
        b"\xff\xfb\x01\xff\xfb\x03\xff\xfd\x18\xff\xfa\x18\x01\xff\xf0\xff\xfd\x1f\xff\xfd\x00\xff\xfb\x00hello\xff\xff\r\x00x\xff\xf9".to_vec(),
        b"\xff\xfd\x20\xff\xfa\x20\x01\xff\xf0\xff\xfd\x27\xff\xfa\x27\x01\x00USER\x03X\xff\xf0\xff\xfc\x01\xff\xfe\x18\xff\xfa\x1f".to_vec(),
    ]
}

fn telnet(data: &[u8]) {
    let mut t = Telnet::new("xterm-256color", (80, 25));
    let (mut plain, mut said) = (0, 0);
    for piece in data.chunks(50) {
        plain += t.feed(piece).len();
        said += t.answers().len();
        t.resize((plain as u16, 25));
        t.send(piece);
    }
    t.binary();
    t.text();
    _ = (t.speaks(), t.echoes());
    assert!(plain <= data.len() && said <= data.len() * 30 + 200, "{plain} {said}");
}

fn crc16(bytes: &[u8]) -> [u8; 2] {
    bytes.iter().fold(0u16, |c, b| (0..8).fold(c ^ (*b as u16) << 8, |c, _| c << 1 ^ if c >> 15 == 1 { 0x1021 } else { 0 })).to_be_bytes()
}

fn escaped(bytes: &[u8]) -> Vec<u8> {
    bytes.iter().flat_map(|b| if b & 0x60 == 0 { vec![0x18, b ^ 0x40] } else { vec![*b] }).collect()
}

/// A piece with its kind, as it goes over the line.
fn sent(piece: &[u8]) -> Vec<u8> {
    let (kind, rest) = piece.split_first().unwrap_or((&0, &[]));
    let five: [u8; 5] = std::array::from_fn(|i| rest.get(i).copied().unwrap_or(0));
    match kind % 8 {
        // Headers of ZMODEM, in both ways, and data with its end.
        1 => {
            let all: String = [&five[..], &crc16(&five)].concat().iter().map(|b| format!("{b:02x}")).collect();
            [b"**\x18B", all.as_bytes(), b"\r\x8a\x11"].concat()
        }
        2 => [&b"*\x18A"[..], &escaped(&five), &escaped(&crc16(&five))].concat(),
        3 => {
            let (end, data) = rest.split_first().unwrap_or((&0, &[]));
            let end = b'h' + end % 4;
            [&escaped(data)[..], &[0x18, end], &escaped(&crc16(&[data, &[end]].concat()))].concat()
        }
        // A block of XMODEM with either sum.
        n @ (4 | 5) => {
            let mut data = rest.get(1..).unwrap_or_default().to_vec();
            data.resize(if data.len() > 128 { 1024 } else { 128 }, 0x1A);
            let head = [if data.len() > 128 { 2 } else { 1 }, five[0], !five[0]];
            let sum = if n == 4 { crc16(&data).to_vec() } else { vec![data.iter().fold(0u8, |a, b| a.wrapping_add(*b))] };
            [&head[..], &data, &sum].concat()
        }
        // One of Punter.
        6 => {
            let (add, turn) = rest.iter().fold((0u16, 0u16), |(a, t), b| (a.wrapping_add(*b as u16), (t ^ *b as u16).rotate_left(1)));
            [&add.to_le_bytes()[..], &turn.to_le_bytes(), rest].concat()
        }
        _ => rest.to_vec(),
    }
}

const PROTOCOLS: [Protocol; 5] = [Protocol::Zmodem, Protocol::Ymodem, Protocol::Xmodem, Protocol::Xmodem1k, Protocol::Punter];

fn transfers() -> Vec<Vec<u8>> {
    let with = |how: u8, all: &[&[u8]]| [&[how][..], &pieces(all)].concat();
    let name = |kind| [&[kind][..], b"\x00a.txt\x005 0 0 0\0"].concat();
    vec![
        with(0, &[&[1, 0, 0, 0, 0, 0], &[2, 4, 0, 0, 0, 0], &[&[3, 3][..], b"a.txt\x005 0 0\0"].concat(), &[2, 10, 0, 0, 0, 0], b"\x03\x01hel", b"\x03\x00lo", &[2, 11, 5, 0, 0, 0], &[1, 8, 0, 0, 0, 0], b"\x00OO"]),
        with(1, &[&name(4), b"\x04\x01hello", b"\x00\x04", b"\x00\x04", b"\x04\x00"]),
        with(2, &[b"\x05\x01hello", b"\x04\x02hello", b"\x00\x04", b"\x00\x04"]),
        with(4, &[b"\x00GOO", b"\x06\x07\xff\xff\x01", b"\x00ACKS/B", b"\x06\x07\x00\x00", b"\x00ACKS/B", b"\x06\x0a\xff\xffabc", b"\x00ACKS/BSYN"]),
        with(8, &[&[1, 1, 0, 0, 0, 0x23], &[1, 9, 0, 0, 0, 0], &[1, 9, 100, 0, 0, 0], &[1, 1, 0, 0, 0, 0], &[1, 8, 0, 0, 0, 0]]),
        with(9, &[b"\x00C", b"\x00\x06C", b"\x00\x06\x06", b"\x00\x15\x06", b"\x00\x06\x06"]),
        with(10, &[b"\x00\x15", b"\x00\x06\x06\x06", b"\x00\x06"]),
        with(12, &[b"\x00GOO", b"\x00ACK", b"\x00S/B", b"\x00GOO", b"\x00ACKS/BGOOSYN"]),
    ]
}

/// The lowest three bits: the protocol; the next one: whether files go there.
fn transfer(data: &[u8]) {
    let mut input = Input(data);
    let how = input.byte();
    let protocol = PROTOCOLS[(how & 7) as usize % 5];
    let files = || vec![File { name: b"a.txt".to_vec(), size: Some(300), kind: Some(1) }, File { name: vec![b'x'; 300], size: Some(0), kind: None }];
    let mut now = 0;
    let mut t = if how & 8 == 0 { Transfer::receive(protocol, now) } else { Transfer::send(protocol, files(), now) };
    let (mut ear, mut said, mut heard, mut came) = (Ear::default(), 0, 0, 0);
    for round in 0..3000 {
        now += 10;
        let piece = if input.is_empty() { Vec::new() } else { sent(input.piece()) };
        came += piece.len();
        _ = ear.hear(&piece);
        if piece.is_empty() {
            now += 2000;
            t.turn(now);
        } else {
            assert!(t.feed(&piece, now) <= piece.len());
        }
        while let Some(news) = t.news() {
            match news {
                News::File(f) if f.name.first() == Some(&b's') => t.skip(now),
                News::File(_) => _ = t.take(if how & 16 == 0 { 0 } else { 100 }, now),
                News::Data(d) => heard += d.len(),
                News::Want { file, at, size } => {
                    let of = files()[file].size.unwrap_or(0);
                    assert!(at + size as u64 <= of && size <= 8192, "{at} {size}");
                    t.give(at, &vec![7; size], now);
                }
                _ => (),
            }
        }
        said += t.out().len();
        if t.is_over() {
            break;
        }
        assert!(round < 2900, "it doesn't end");
    }
    assert!(heard <= came && said <= 100_000 + came * 2100, "{heard} {came} {said}");
}

fn cells() -> Vec<Vec<u8>> {
    vec![b"\x50\x19\x00\x01\x02\x03abc\xff\xfe".to_vec(), b"\x28\x19\x01\xff\x00\x10xyz".to_vec()]
}

/// The screen with any letters in any colours.
fn cell(data: &[u8]) {
    use flyback_term::{Faces, Screen};
    let mut input = Input(data);
    let (columns, rows, how) = (input.byte() as usize, input.byte() as usize, input.byte());
    let mut all = Vec::new();
    while !input.is_empty() {
        let letter = char::from_u32(u32::from(input.word()) | u32::from(input.byte() & 1) << 16).unwrap_or('?');
        let (ink, paper, more) = (input.byte(), input.byte(), input.byte());
        all.push(flyback_home::Cell { letter, ink, paper, underline: more & 1 != 0, blink: more & 2 != 0 });
    }
    let letters = [Letters::Ansi, Letters::Petscii, Letters::Topaz][how as usize % 3];
    let cells = Cells { columns, rows, cells: all, colours: vec![0xFF_FFFF, 0xFF], border: 7, framed: false, letters, cursor: Some((how as usize, how as usize)), status: Vec::new(), open: how & 8 != 0, photo: None };
    let mut t = Transcript::default();
    t.blocks.push(Block { parts: vec![Part::Cells(std::sync::Arc::new(cells))], ..Default::default() });
    for (_, mode) in flyback_proto::Mode::PRESETS.into_iter().skip(how as usize / 64).step_by(4) {
        let mut screen = Screen::new(mode, how & 16 != 0, std::sync::Arc::new(Faces::default()));
        screen.show(&t, 1000);
        let mut line = vec![0; mode.width()];
        (0..mode.height()).for_each(|y| screen.draw(y, &mut line));
    }
}
