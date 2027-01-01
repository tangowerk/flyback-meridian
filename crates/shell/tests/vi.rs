//! `vi`: what its keys do, compared with what vim did with the same ones.
mod common;

use common::{Desk, Fake, flat};
use luneo_beam_home::{Kind, Page, Part};
use luneo_beam_shell::{Button, Key};

fn page(d: &Desk) -> &Page {
    let last = d.shell.transcript().blocks.last().unwrap();
    last.parts.iter().find_map(|p| if let Part::Page(p) = p { Some(p) } else { None }).expect("a page")
}

fn is_open(d: &Desk) -> bool {
    d.shell.transcript().blocks.iter().flat_map(|b| &b.parts).any(|p| matches!(p, Part::Page(_)))
}

fn open(text: &str) -> Desk {
    let mut w = Fake::new();
    w.slow = 0;
    w.put("/home/x", Kind::File, text.as_bytes());
    let mut d = Desk::new(w, "/home", 80);
    d.shell.set_rows(40, 40);
    d.run("vi x");
    d
}

/// `⎋` Escape, `⏎` Enter, `␒` Ctrl+R.
fn keys(d: &mut Desk, keys: &str) {
    for c in keys.chars() {
        let (key, ctrl) = match c {
            '⎋' => (Key::Escape, false),
            '⏎' => (Key::Enter, false),
            '␒' => (Key::Ctrl('r'), true),
            c => (Key::Char(c), false),
        };
        d.shell.press_key(key, false, ctrl, false);
    }
    (0..3).for_each(|_| d.turn());
}

/// The text afterwards, and row and column of the cursor.
fn after(text: &str, typed: &str) -> (String, usize, usize) {
    let mut d = open(text);
    keys(&mut d, typed);
    let (row, column) = page(&d).cursor.unwrap_or((99, 99));
    keys(&mut d, "⎋⎋:w⏎");
    d.settle();
    (d.world.data("/home/x"), row, column)
}

/// What a PC pastes stays as it is; what is typed has the indentation of the line before.
#[test]
fn pasted_text_stays_as_it_is() {
    const CODE: &str = "int main()\n{\n    if (x)\n\tputs(\"a\");\n}\n";
    for command in ["vi", "edit"] {
        let mut d = open("  top\n");
        if command == "vi" {
            // Not as commands.
            d.shell.paste_text("ddx:q!\n");
            (0..3).for_each(|_| d.turn());
            assert!(is_open(&d) && page(&d).rows[0].line[0].text.starts_with("  top"));
            keys(&mut d, "A⏎");
        } else {
            keys(&mut d, ":q⏎");
            d.run("edit x");
            d.shell.press_key(Key::End, false, false, false);
            d.shell.press_key(Key::Enter, false, false, false);
        }
        d.shell.paste_text(CODE);
        assert!(d.shell.takes_pasted());
        if command == "vi" {
            // One step for `u`, with what was typed before it.
            keys(&mut d, "⎋:w⏎");
            d.settle();
            assert_eq!(d.world.data("/home/x"), format!("  top\n  {CODE}\n"));
            keys(&mut d, "u:w⏎");
            d.settle();
            assert_eq!(d.world.data("/home/x"), "  top\n");
            // Into the line below the text, one line of it.
            keys(&mut d, "/");
            d.shell.paste_text("op\nx");
            keys(&mut d, "⏎x:wq⏎");
        } else {
            d.shell.press_key(Key::Ctrl('s'), false, true, false);
        }
        d.settle();
        assert_eq!(d.world.data("/home/x"), if command == "vi" { "  tp\n".into() } else { format!("  top\n  {CODE}\n") });
    }
}

/// Lines with text, keys, text afterwards, row, column. Returns those that are different.
fn compare(cases: &str) -> Vec<String> {
    let plain = |t: &str| t.replace('␤', "\n");
    let empty = |t: String| if t == "\n" { String::new() } else { t };
    let mut wrong = Vec::new();
    for case in cases.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let parts: Vec<&str> = case.split('\t').collect();
        let [text, typed, wanted, row, column] = parts[..] else { panic!("{case}") };
        let now = after(&plain(text), typed);
        let wanted = (empty(plain(wanted)), row.parse().unwrap(), column.parse().unwrap());
        let now = (empty(now.0), now.1, now.2);
        if now != wanted {
            wrong.push(format!("{text}   {typed}\n    vim  {wanted:?}\n    here {now:?}"));
        }
    }
    wrong
}

#[test]
fn as_vim_does_it() {
    let wrong = compare(include_str!("vi.txt"));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// `VI_CASES=file cargo test … --test vi -- --ignored --nocapture more`
#[test]
#[ignore]
fn more_cases() {
    let all = std::fs::read_to_string(std::env::var("VI_CASES").unwrap()).unwrap();
    let lines: Vec<&str> = all.lines().collect();
    let wrong: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = lines.chunks(lines.len().div_ceil(8)).map(|some| s.spawn(move || compare(&some.join("\n")))).collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    wrong.iter().take(4000).for_each(|w| println!("{w}"));
    println!("{} of {} are different", wrong.len(), lines.len());
}

fn shown(d: &Desk) -> Vec<String> {
    page(d).status.iter().map(flat).collect()
}

#[test]
fn saving_and_leaving() {
    let mut d = open("one\ntwo\n");
    keys(&mut d, "x");
    assert!(shown(&d)[0].contains("changed"), "{:?}", shown(&d));
    keys(&mut d, ":q⏎");
    assert!(is_open(&d) && shown(&d).concat().contains("not saved"), "{:?}", shown(&d));
    keys(&mut d, ":w y⏎");
    d.settle();
    assert_eq!((d.world.data("/home/y").as_str(), d.world.data("/home/x").as_str()), ("ne\ntwo\n", "one\ntwo\n"));
    keys(&mut d, "x:w y⏎");
    d.settle();
    assert!(shown(&d).concat().contains("! writes over it"), "{:?}", shown(&d));
    assert_eq!(d.world.data("/home/y"), "ne\ntwo\n");
    keys(&mut d, ":w! y⏎");
    d.settle();
    assert_eq!(d.world.data("/home/y"), "e\ntwo\n");
    keys(&mut d, ":q!⏎");
    d.settle();
    assert!(!is_open(&d));
    assert_eq!(d.world.data("/home/x"), "one\ntwo\n");

    let mut d = open("one\n");
    keys(&mut d, "xZZ");
    d.settle();
    assert!(!is_open(&d));
    assert_eq!(d.world.data("/home/x"), "ne\n");
}

/// Escape is no way out, but the remote has no other keys.
#[test]
fn the_back_button_leaves() {
    let mut d = open("one\n");
    keys(&mut d, "⎋⎋⎋");
    assert!(is_open(&d));
    d.push(Button::Back);
    d.settle();
    assert!(!is_open(&d));
}

#[test]
fn what_is_typed_is_shown() {
    let mut d = open("one\n");
    keys(&mut d, ":%s/o");
    assert!(shown(&d)[0].contains(":%s/o"), "{:?}", shown(&d));
    keys(&mut d, "⎋i");
    assert!(shown(&d)[0].contains("insert"), "{:?}", shown(&d));
    keys(&mut d, "⎋:nonsense⏎");
    assert!(shown(&d).concat().contains("isn't known"), "{:?}", shown(&d));
}

/// While it is open the screen is its own, or the whole terminal of somebody who works in one. Afterwards one line is left of it.
#[test]
fn the_whole_screen() {
    let mut d = open("one\ntwo\n");
    let size = |d: &Desk| (page(d).rows.len(), page(d).status.len(), page(d).whole);
    assert_eq!(size(&d), (39, 1, true));
    assert_eq!(flat(&page(&d).rows[20].line), "~");
    d.shell.click_text(d.shell.transcript().focus.unwrap(), 1, 2);
    d.settle();
    assert_eq!(page(&d).cursor, Some((1, 2)));
    d.shell.set_terminal(Some((132, 60)));
    d.settle();
    assert_eq!(size(&d), (59, 1, true));
    d.shell.set_terminal(None);
    d.columns = 40;
    d.shell.set_rows(19, 19);
    d.settle();
    assert_eq!(size(&d), (17, 2, true));
    // A question is asked among the answers, and then it has the screen again.
    keys(&mut d, "x");
    d.push(Button::Back);
    assert!(d.shell.transcript().whole_page().is_none() && d.last().contains("<Save> <Discard> <Go on editing>"));
    keys(&mut d, "g");
    d.settle();
    assert!(d.shell.transcript().whole_page().is_some());
    keys(&mut d, ":wq⏎");
    d.settle();
    // Only the line stays that opened it.
    assert!(!is_open(&d) && d.last().is_empty(), "{}", d.last());
}
