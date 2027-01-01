//! Compared with what another terminal made of the same bytes.
use flyback_tty::{Held, Kind, Mouse, MouseAct::{self, *}, MouseButton::*, Terminal};

fn bytes(shown: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = shown.as_bytes();
    while let Some((b, r)) = rest.split_first() {
        if *b == b'\\' {
            out.push(u8::from_str_radix(std::str::from_utf8(&r[1..3]).unwrap(), 16).unwrap());
            rest = &r[3..];
        } else {
            out.push(*b);
            rest = r;
        }
    }
    out
}

/// Text, row, column and colours.
fn shown(t: &Terminal) -> (String, usize, usize, String) {
    let s = t.screen();
    let (mut text, mut colours) = (Vec::new(), Vec::new());
    for row in s.cells().chunks(s.columns()) {
        text.push(row.iter().map(|c| c.letter).collect::<String>().trim_end().to_string());
        let one = |c: &flyback_tty::Cell| if c.letter == ' ' { "-".into() } else { format!("{}.{}{}", c.ink, c.paper, if c.underline { "u" } else { "" }) };
        colours.push(row.iter().map(one).collect::<Vec<_>>().join(" "));
    }
    let (row, column) = t.place();
    (text.join("␤"), row, column, colours.join("␤"))
}

fn compare(cases: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    for case in cases.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let parts: Vec<&str> = case.split('\t').collect();
        let [input, text, row, column, colours, back] = parts[..] else { panic!("{case}") };
        let mut t = Terminal::new(Kind::Xterm, 20, 6);
        t.feed(&bytes(input));
        let now = shown(&t);
        let wanted = (text.to_string(), row.parse().unwrap(), column.parse().unwrap(), colours.to_string());
        let answers = t.answers();
        if now != wanted || answers != bytes(back) {
            let colours = if now.3 == wanted.3 { String::new() } else { format!("\n    colours {}\n       here {}", wanted.3, now.3) };
            wrong.push(format!("{input}\n    there {:?} {back}\n    here  {:?} {}{colours}", (wanted.0, wanted.1, wanted.2), (now.0, now.1, now.2), answers.escape_ascii()));
        }
    }
    wrong
}

#[test]
fn as_another_one_does_it() {
    let wrong = compare(include_str!("xterm.txt"));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// `TTY_CASES=file cargo test -p flyback-tty --test xterm -- --ignored --nocapture more`
#[test]
#[ignore]
fn more_cases() {
    let all = std::fs::read_to_string(std::env::var("TTY_CASES").unwrap()).unwrap();
    let wrong = compare(&all);
    wrong.iter().for_each(|w| println!("{w}"));
    println!("{} of {} are different", wrong.len(), all.lines().count());
}

#[test]
fn the_mouse() {
    let mut t = Terminal::new(Kind::Xterm, 300, 24);
    let say = |t: &Terminal, column, act: MouseAct| String::from_utf8_lossy(&t.mouse(Mouse { row: 2, column, act, held: Held::default() })).into_owned();
    // Nobody asked: only the wheel does something, and only in the second screen.
    assert_eq!((say(&t, 4, Down(Left)), say(&t, 4, Wheel { up: true }), t.wants_mouse()), (String::new(), String::new(), false));
    t.feed(b"\x1B[?1049h");
    assert_eq!((say(&t, 4, Wheel { up: true }), say(&t, 4, Down(Left))), ("\x1B[A".repeat(3), String::new()));
    t.feed(b"\x1B[?1h");
    assert_eq!(say(&t, 4, Wheel { up: false }), "\x1BOB".repeat(3));
    t.feed(b"\x1B[?1007l");
    assert_eq!(say(&t, 4, Wheel { up: false }), "");

    t.feed(b"\x1B[?1000h");
    assert!(t.wants_mouse());
    assert_eq!([say(&t, 4, Down(Right)), say(&t, 4, Up(Right)), say(&t, 4, Wheel { up: false }), say(&t, 4, Move(Some(Left)))], ["\x1B[M\"%#", "\x1B[M#%#", "\x1B[Ma%#", ""]);
    assert_eq!(say(&t, 250, Down(Left)), "", "there is no byte for it");
    t.feed(b"\x1B[?1002h\x1B[?1006h");
    assert_eq!([say(&t, 250, Down(Left)), say(&t, 4, Up(Middle)), say(&t, 999, Move(Some(Left))), say(&t, 4, Move(None)), say(&t, 0, Wheel { up: true })], ["\x1B[<0;251;3M", "\x1B[<1;5;3m", "\x1B[<32;300;3M", "", "\x1B[<64;1;3M"]);
    t.feed(b"\x1B[?1003h");
    assert_eq!(say(&t, 4, Move(None)), "\x1B[<35;5;3M");
    let held = t.mouse(Mouse { row: 0, column: 0, act: Down(Left), held: Held { shift: true, ctrl: true, alt: true, ..Held::default() } });
    assert_eq!(held, b"\x1B[<28;1;1M");
    t.feed(b"\x1B[?1003l");
    assert!(!t.wants_mouse());
    t.feed(b"\x1B[?9h\x1Bc");
    assert!(!t.wants_mouse());
    assert!(Terminal::new(Kind::Petscii, 40, 25).mouse(Mouse { row: 0, column: 0, act: Down(Left), held: Held::default() }).is_empty());
}
