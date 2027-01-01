//! What isn't as in xterm: PCs, the C64, the Amiga; keys; telnet.
use flyback_tty::{Held, Key, Kind, Terminal, telnet::Telnet};

const NO: Held = Held { shift: false, ctrl: false, alt: false, how: flyback_tty::How::Anew };
const CTRL: Held = Held { ctrl: true, ..NO };
const ALT: Held = Held { alt: true, ..NO };

fn rows(t: &Terminal) -> Vec<String> {
    t.screen().cells().chunks(t.screen().columns()).map(|r| r.iter().map(|c| c.letter).collect::<String>().trim_end().into()).collect()
}

fn fed(kind: Kind, columns: usize, bytes: &[u8]) -> Terminal {
    let mut t = Terminal::new(kind, columns, 4);
    t.feed(bytes);
    t
}

#[test]
fn letters_of_the_pc() {
    let t = fed(Kind::Ansi, 12, b"\xC9\xCD\xBB \x01\x03 \x84\xE1\xB0\xDB");
    assert_eq!(rows(&t)[0], "╔═╗ ☺♥ äß░█");
    // All that is in a set comes back as the byte it was.
    for b in 1..=255 {
        let c = flyback_tty::letters::pc(b);
        assert_eq!(flyback_tty::letters::to_pc(c), Some(b), "{c}");
    }
}

#[test]
fn colours_of_the_pc() {
    let t = fed(Kind::Ansi, 10, b"\x1B[1;33;44ma\x1B[5mb\x1B[0;7mc\x1B[?33h\x1B[0;5;41md");
    let look: Vec<_> = t.screen().cells()[..4].iter().map(|c| (c.ink, c.paper, c.blink)).collect();
    assert_eq!(look, [(11, 4, false), (11, 4, true), (0, 7, false), (7, 9, false)]);
    assert_eq!(t.colours()[11], 0xFFFF55);
    // Those of xterm become the nearest here: the dark red is nearer to a full one than the bright one, which has green and blue.
    let t = fed(Kind::Ansi, 10, b"\x1B[38;5;196ma\x1B[38;2;0;0;170mb");
    assert_eq!((t.screen().cells()[0].ink, t.screen().cells()[1].ink), (1, 4));
}

#[test]
fn a_full_line_goes_on_at_once() {
    let t = fed(Kind::Ansi, 4, b"abcd\r\nx");
    assert_eq!(rows(&t), ["abcd", "", "x", ""]);
    let t = fed(Kind::Xterm, 4, b"abcd\r\nx");
    assert_eq!(rows(&t), ["abcd", "x", "", ""]);
    // Without: the last letter is written over.
    let t = fed(Kind::Ansi, 4, b"\x1B[?7labcdef");
    assert_eq!((rows(&t)[0].as_str(), t.place()), ("abcf", (0, 3)));
}

#[test]
fn as_ansi_sys_has_it() {
    let t = fed(Kind::Ansi, 8, b"abc\r\ndef\x1B[2Jx");
    assert_eq!(rows(&t), ["x", "", "", ""]);
    let t = fed(Kind::Ansi, 8, b"abc\x0Cy");
    assert_eq!(rows(&t)[0], "y");
    // Music isn't text, and the place comes back without its colour.
    let t = fed(Kind::Ansi, 8, b"a\x1B[31m\x1B[s\x1B[32mb\x1B[|MFT120L4CDE\x0E\x1B[uc");
    assert_eq!((rows(&t)[0].as_str(), t.screen().cells()[1].ink), ("ac", 2));
    let mut t = fed(Kind::Ansi, 80, b"\x1B[999;999H\x1B[6n\x1B[255n");
    assert_eq!(t.answers(), b"\x1B[4;80R\x1B[4;80R");
    assert!(t.answers().is_empty());
}

#[test]
fn the_amiga() {
    let t = fed(Kind::Amiga, 10, b"\x9B33mGr\xFC\xDFe");
    assert_eq!((rows(&t)[0].as_str(), t.screen().cells()[0].ink), ("Grüße", 3));
    assert_eq!(t.key(Key::Char('ü'), NO), [0xFC]);
}

#[test]
fn empty_places_have_the_paper() {
    let t = fed(Kind::Xterm, 4, b"\x1B[41m\x1B[2J\x1B[42mab\x1B[K\x1B[4;1H\n\x1B[0m\x1B[H\x1B[1K");
    let papers: Vec<u8> = t.screen().cells().iter().map(|c| c.paper).collect();
    assert_eq!(papers, [0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2]);
}

#[test]
fn rows_to_look_back_at() {
    let mut t = Terminal::new(Kind::Xterm, 4, 2);
    t.feed(b"a\r\nb\r\nc\r\nd");
    let mut s = t.screen().clone();
    assert_eq!(s.take_gone().iter().map(|r| r[0].letter).collect::<String>(), "ab");
    // The second screen has none, and the first one comes back.
    let mut t = fed(Kind::Xterm, 4, b"one\x1B[?1049h1\r\n2\r\n3\r\n4\r\n5\x1B[?1049l");
    assert_eq!((rows(&t)[0].as_str(), t.screen().clone().take_gone().len(), t.place()), ("one", 0, (0, 3)));
    t.resize(2, 6);
    assert_eq!((rows(&t).len(), rows(&t)[0].as_str(), t.place()), (6, "on", (0, 1)));
}

#[test]
fn another_size_on_the_second_screen() {
    let mut t = fed(Kind::Xterm, 6, b"one\r\ntwo\x1B[?1049hx");
    t.resize(3, 2);
    t.feed(b"\x1B[?1049l");
    assert_eq!(rows(&t), ["one", "two"]);
}

/// Screen codes as the C64 has them.
fn codes(t: &Terminal) -> Vec<Vec<u32>> {
    t.screen().cells().chunks(t.screen().columns()).map(|r| r.iter().map(|c| c.letter as u32).collect()).collect()
}

#[test]
fn letters_of_the_c64() {
    let t = fed(Kind::Petscii, 8, b"A\xC1a1@\x12B\x92\xFF");
    assert_eq!(codes(&t)[0], [1, 65, 65, 49, 0, 130, 94, 32]);
    // Small letters: all of the screen changes. Return ends what is reversed.
    let t = fed(Kind::Petscii, 4, b"\x12A\rB\x0E");
    assert_eq!((codes(&t)[0][0], codes(&t)[1][0], codes(&t)[3][3]), (256 + 129, 256 + 2, 256 + 32));
    // Not if it is fixed.
    let t = fed(Kind::Petscii, 4, b"\x08\x0EA");
    assert_eq!(codes(&t)[0][0], 1);
}

#[test]
fn ways_and_colours_of_the_c64() {
    let t = fed(Kind::Petscii, 4, b"\x05A\x1CB\x9D\x9D\x11\x9EC\x91\x1DD\x13\x1D\x14");
    assert_eq!((codes(&t)[0][..3].to_vec(), codes(&t)[1][0]), (vec![2, 4, 32], 3));
    let inks: Vec<u8> = t.screen().cells()[..2].iter().map(|c| c.ink).collect();
    assert_eq!((inks, t.screen().cells()[4].ink), (vec![2, 7], 7));
    // A full line goes on below, and at the end all of it rolls.
    let t = fed(Kind::Petscii, 4, b"ABCDEFGHIJKLMNOPQ");
    assert_eq!((codes(&t)[0][0], codes(&t)[3][0], t.place()), (5, 17, (3, 1)));
    let t = fed(Kind::Petscii, 4, b"AB\x93C\x9D\x94D");
    assert_eq!(codes(&t)[0], [4, 3, 32, 32]);
}

#[test]
fn keys_of_the_c64() {
    let t = Terminal::new(Kind::Petscii, 40, 25);
    let key = |k, h| t.key(k, h);
    assert_eq!([key(Key::Char('a'), NO), key(Key::Char('A'), NO), key(Key::Enter, NO), key(Key::Backspace, NO)], [[0x41], [0xC1], [13], [20]]);
    assert_eq!([key(Key::F(1), NO), key(Key::F(2), NO), key(Key::F(7), NO), key(Key::F(8), NO)], [[133], [137], [136], [140]]);
    assert_eq!([key(Key::Char('1'), CTRL), key(Key::Char('1'), ALT), key(Key::Char('9'), CTRL), key(Key::Char('c'), CTRL)], [[144], [129], [18], [3]]);
}

#[test]
fn keys() {
    let mut t = Terminal::new(Kind::Xterm, 80, 25);
    assert_eq!((t.key(Key::Up, NO), t.key(Key::Up, CTRL), t.key(Key::F(1), NO), t.key(Key::F(5), ALT)), (b"\x1B[A".to_vec(), b"\x1B[1;5A".to_vec(), b"\x1BOP".to_vec(), b"\x1B[15;3~".to_vec()));
    t.feed(b"\x1B[?1h\x1B[?2004h");
    assert_eq!((t.key(Key::Up, NO), t.key(Key::Char('ü'), NO), t.key(Key::Char('x'), ALT), t.key(Key::Char('c'), CTRL)), (b"\x1BOA".to_vec(), "ü".as_bytes().to_vec(), b"\x1Bx".to_vec(), vec![3]));
    assert_eq!(t.paste("a\r\nb\x1B[201~"), b"\x1B[200~a\rb[201~\x1B[201~");
    let t = Terminal::new(Kind::Ansi, 80, 25);
    assert_eq!((t.key(Key::Char('ü'), NO), t.key(Key::Char('漢'), NO), t.key(Key::PageUp, NO), t.key(Key::Backspace, NO)), (vec![0x81], vec![], b"\x1B[V".to_vec(), vec![8]));
}

#[test]
fn telnet() {
    let mut t = Telnet::new("ansi-bbs", (80, 25));
    // Who doesn't speak it gets everything as it is.
    assert_eq!((t.feed(b"a\r\0b"), t.send(b"\r\xFF")), (b"a\r\0b".to_vec(), b"\r\xFF".to_vec()));
    // Cut at every place.
    let come = b"hi\xFF\xFF\xFF\xFB\x01\xFF\xFD\x18\xFF\xFD\x1F\xFF\xFA\x18\x01\xFF\xF0\xFF\xFD\x06\xFF\xF1x\r\0\r\ny";
    for cut in 0..come.len() {
        let mut t = Telnet::new("ansi-bbs", (80, 255));
        let mut text = t.feed(&come[..cut]);
        text.extend(t.feed(&come[cut..]));
        assert_eq!(text, b"hi\xFFx\r\r\ny", "{cut}");
        assert_eq!(t.answers(), b"\xFF\xFD\x01\xFF\xFB\x18\xFF\xFB\x1F\xFF\xFA\x1F\x00\x50\x00\xFF\xFF\xFF\xF0\xFF\xFA\x18\x00ansi-bbs\xFF\xF0\xFF\xFC\x06");
        assert!(t.echoes());
        assert_eq!(t.send(b"a\r\xFF"), b"a\r\0\xFF\xFF");
        // What is known already isn't answered again.
        t.feed(b"\xFF\xFB\x01\xFF\xFD\x18");
        assert!(t.answers().is_empty());
        t.resize((40, 25));
        assert_eq!(t.answers(), b"\xFF\xFA\x1F\x00\x28\x00\x19\xFF\xF0");
        t.feed(b"\xFF\xFC\x01\xFF\xFD\x00");
        assert_eq!((t.answers(), t.echoes(), t.send(b"\r")), (b"\xFF\xFE\x01\xFF\xFB\x00".to_vec(), false, b"\r".to_vec()));
    }
}

#[test]
fn telnet_for_files() {
    let mut t = Telnet::new("ansi-bbs", (80, 25));
    assert_eq!(t.feed(b"\xFFA\xFF\xFF"), b"\xFFA\xFF");
    t.binary();
    assert!(t.answers().is_empty(), "nobody has spoken telnet yet");
    assert_eq!(t.feed(b"\xFF\xFB\xFF\xFF"), b"\xFF\xFB\xFF\xFF");
    t.text();
    t.feed(b"\xFF\xFB\x01");
    t.answers();
    t.binary();
    assert_eq!(t.answers(), b"\xFF\xFB\x00\xFF\xFD\x00");
    // The answers to that aren't answered again.
    assert_eq!((t.feed(b"\xFF\xFD\x00\xFF\xFB\x00\r\0\xFF\xFF"), t.answers()), (b"\r\0\xFF".to_vec(), vec![]));
    assert_eq!(t.send(b"\r\xFF"), b"\r\xFF\xFF");
    // Who doesn't want that gets the old way.
    t.feed(b"\xFF\xFE\x00\xFF\xFC\x00");
    assert_eq!((t.send(b"\r"), t.feed(b"\r\0x")), (b"\r\0".to_vec(), b"\rx".to_vec()));
}

/// Whatever comes, in whatever size.
#[test]
fn anything() {
    let mut random = 7u64;
    let mut dice = move |n: usize| {
        random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (random >> 33) as usize % n
    };
    const PARTS: &[&[u8]] = &[
        b"\x1B[", b"\x1B", b"65535", b";", b"?", b"0", b"3", b"r", b"H", b"\x1B[?1049h", b"\x1B[?1049l", b"\x1B[?6h", b"\x1B7", b"\x1B8", b"\x1B[4h", b"\x1B[65535b", "漢".as_bytes(), b"\x1B[2;3r", b"\x1B]0;", b"\x07", b"\n",
        b"\x1B[65535L", b"\x1B[65535S", b"\x1B[3g", b"\t", b"\x1BH", b"\x1B[38;2;", b"\x1B[48:2::1:2:3m", b"\x1BM", b"\x1Bc", b"\x9B", b"\xF0\x9F",
    ];
    for kind in [Kind::Ansi, Kind::Xterm, Kind::Petscii, Kind::Amiga] {
        for _ in 0..300 {
            let mut t = Terminal::new(kind, dice(5) * 20, dice(26));
            for _ in 0..200 {
                match dice(10) {
                    0 => t.resize(dice(90), dice(30)),
                    1..=6 => t.feed(PARTS[dice(PARTS.len())]),
                    _ => t.feed(&[dice(256) as u8, dice(256) as u8]),
                }
                let s = t.screen();
                assert_eq!(s.cells().len(), s.columns() * s.rows());
                assert!(s.cursor().is_none_or(|(r, c)| r < s.rows() && c < s.columns()));
                let most = t.colours().len();
                assert!(s.cells().iter().all(|c| (c.ink.max(c.paper) as usize) < most));
            }
        }
    }
}
