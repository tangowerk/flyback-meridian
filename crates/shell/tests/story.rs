//! Text adventures in the shell: the screen, what is on the card, and how one leaves and goes on. What a story does is tested in crates/story.

mod common;
#[path = "../../story/tests/common/mod.rs"]
mod stories;

use common::{Desk, Fake};
use luneo_beam_home::*;
use luneo_beam_shell::Button;
use std::sync::Arc;

const ESCAPE: u8 = 0x29;
const F9: u8 = 0x42;

/// With the story that saves after every line, see `stories::moves`.
fn desk(columns: usize) -> Desk {
    let mut world = Fake::new();
    world.put("/games/story", Kind::Folder, b"");
    world.put("/games/story/Moves.z3", Kind::Game, &stories::moves());
    let mut d = Desk::new(world, "/home", columns);
    d.shell.set_screen(columns);
    d
}

fn turns(d: &mut Desk, n: usize) {
    (0..n).for_each(|_| d.turn());
}

fn screen(d: &Desk) -> Arc<Cells> {
    let find = |p: &Part| if let Part::Cells(c) = p { Some(c.clone()) } else { None };
    d.shell.transcript().blocks.iter().rev().find_map(|b| b.parts.iter().find_map(find)).expect("no screen")
}

fn text(d: &Desk) -> String {
    let s = screen(d);
    (0..s.rows).map(|r| s.text(r).trim_end().to_string() + "\n").collect::<String>().trim_end().into()
}

fn says(d: &mut Desk, line: &str) {
    d.shell.text(line);
    d.shell.text("\n");
    turns(d, 400);
}

fn key(d: &mut Desk, usage: u8) {
    d.shell.key(usage, true);
    d.shell.key(usage, false);
    turns(d, 400);
}

fn is_over(d: &mut Desk) {
    d.settle();
    assert!(!d.shell.is_busy() && !d.shell.is_writing() && !screen(d).open, "{}", d.last());
}

/// All files of the card below the states of stories.
fn kept(d: &Desk) -> Vec<String> {
    d.world.nodes.iter().filter(|(p, n)| p.starts_with("/saves/story/") && n.kind != Kind::Folder).map(|(p, _)| p["/saves/story/".len()..].to_string()).collect()
}

const PLACE: &str = "moves 0-261231-0000/";

#[test]
fn begins_leaves_and_goes_on() {
    let mut d = desk(80);
    // The beginning of its name is enough.
    says(&mut d, "run mov");
    let s = screen(&d);
    assert_eq!((s.columns, s.rows, s.open, s.text(24), s.cursor), (80, 25, true, ">".into(), Some((24, 1))));
    assert!(s.status[0][0].text.starts_with("Esc leaves"));
    // Letters of a German keyboard, which are no commands here.
    d.shell.text("ls größe");
    turns(&mut d, 100);
    assert_eq!(screen(&d).text(24), ">ls größe");
    assert!(kept(&d).is_empty(), "nobody has played yet");
    says(&mut d, "");
    assert!(text(&d).ends_with("Save under which name? [1]"), "{}", text(&d));
    says(&mut d, "cave");
    assert_eq!(kept(&d), [format!("{PLACE}cave.qzl")]);
    // Escape leaves only the question here.
    key(&mut d, ESCAPE);
    assert!(screen(&d).open && text(&d).ends_with("\n>"), "{}", text(&d));
    let before = text(&d);
    // After some seconds without a key it is kept, whatever happens to the power.
    turns(&mut d, 4500);
    assert_eq!(kept(&d), [format!("{PLACE}cave.qzl"), format!("{PLACE}last.auto")]);
    key(&mut d, ESCAPE);
    is_over(&mut d);
    assert_eq!(d.run("echo there"), "there");
    // The file has another name now: the story is the same.
    let file = d.world.nodes.remove("/games/story/moves.z3").unwrap();
    d.world.put("/home/other name.z3", Kind::Game, &file.data);
    says(&mut d, "'other name.z3'");
    assert_eq!(text(&d), before);
    assert!(screen(&d).status[0][0].text.starts_with("Goes on where you stopped"));
    says(&mut d, "again");
    assert!(text(&d).ends_with("Save under which name? [cave]"), "{}", text(&d));
    key(&mut d, ESCAPE);
    // Its number says which move it is: the second one.
    assert!(text(&d).contains("\n2\n\nSaved: cave"), "{}", text(&d));
    says(&mut d, "cave");
    assert!(text(&d).contains("\n1\n\nSaved: cave"), "{}", text(&d));
    d.push(Button::Back);
    d.push(Button::Back);
    is_over(&mut d);
}

#[test]
fn a_narrow_screen_and_its_colours() {
    let mut d = desk(38);
    says(&mut d, "run moves");
    let s = screen(&d);
    assert_eq!((s.columns, s.rows), (38, 25));
    assert!(s.status[0][0].text.chars().count() <= 38);
    let white = s.colours.clone();
    key(&mut d, F9);
    assert_ne!(screen(&d).colours, white);
    assert_eq!(screen(&d).status[0][0].text, "Colours: amber");
    key(&mut d, ESCAPE);
    is_over(&mut d);
    assert_eq!((kept(&d), d.world.data("/saves/STORY/colours.txt")), (vec!["colours.txt".to_string()], "amber\n".into()));
    says(&mut d, "run moves");
    let amber = screen(&d).colours.clone();
    assert!(amber != white && amber[1] >> 16 > 0xC0 && amber[1] & 0xFF < 0x40);
    // Somebody comes in with a small terminal.
    d.shell.set_terminal(Some((60, 20)));
    turns(&mut d, 100);
    let s = screen(&d);
    assert_eq!((s.columns, s.rows), (60, 19));
    key(&mut d, ESCAPE);
    is_over(&mut d);
}

#[test]
fn what_cannot_be_played_says_why() {
    let mut d = desk(80);
    let mut six = stories::moves();
    six[0] = 6;
    d.world.put("/games/story/six.z6", Kind::Game, &six);
    d.world.put("/games/story/bad.z5", Kind::Game, b"nothing");
    d.world.put("/games/story/OLD.DAT", Kind::File, &stories::moves());
    d.world.put("/home/list.dat", Kind::File, &[b'a'; 200]);
    d.world.put("/games/story/huge.z8", Kind::Game, &vec![8; (512 << 10) + 1]);
    assert_eq!(d.run("run six"), "run: six.z6: a story of version 6, with pictures: only versions 1 to 5, 7 and 8 can be played");
    assert_eq!(d.run("run bad"), "run: bad.z5: this is no story file");
    assert_eq!(d.run("run huge"), "run: huge.z8: too large for a story: 512 KB at most");
    assert_eq!(d.run("run list.dat"), "run: list.dat: isn't a game, a song, a picture or a state");
    assert!(d.run("run moves | cat").contains("somebody in front"));
    // As they came on disks.
    says(&mut d, "run /games/story/old.dat");
    assert_eq!(screen(&d).text(24), ">");
    key(&mut d, ESCAPE);
    // A damaged state isn't the end of a story.
    let place = format!("/saves/STORY/{PLACE}last.auto");
    d.run("mkdir /saves /saves/STORY '/saves/STORY/Moves 0-261231-0000'");
    d.world.put(&place, Kind::File, b"FORM");
    says(&mut d, "run moves");
    assert_eq!((screen(&d).text(24), &*screen(&d).status[0][0].text), (">".into(), "The last state can't be read"));
    // It is stopped by a fault: the reason stands behind its last picture.
    let mut bad = stories::moves();
    bad[stories::CODE + 6] = 0xBE;
    key(&mut d, ESCAPE);
    d.world.put("/games/story/broken.z3", Kind::Game, &bad);
    let said = d.run("run broken");
    assert!(said.ends_with("broken.z3: the story is damaged: no instruction be at 00486"), "{said}");
    assert_eq!(d.run("echo there"), "there");
}

#[test]
fn a_card_that_takes_nothing_is_said() {
    let mut d = desk(80);
    says(&mut d, "run moves");
    d.world.room = 0;
    says(&mut d, "x");
    says(&mut d, "cave");
    assert!(text(&d).contains("[Not saved: "), "{}", text(&d));
    key(&mut d, ESCAPE);
    key(&mut d, ESCAPE);
    is_over(&mut d);
    assert!(d.last().contains("full"), "{}", d.last());
}

#[test]
fn zork() {
    let Some(file) = stories::zork(1) else { return };
    let mut d = desk(80);
    d.world.put("/games/story/Zork I.z3", Kind::Game, &file);
    says(&mut d, "run zork");
    turns(&mut d, 400);
    assert!(screen(&d).text(0).starts_with(" West of House"), "{}", text(&d));
    says(&mut d, "open mailbox");
    says(&mut d, "take leaflet");
    says(&mut d, "quit");
    says(&mut d, "y");
    is_over(&mut d);
    says(&mut d, "run zork");
    says(&mut d, "inventory");
    assert!(text(&d).ends_with("You are carrying:\n  A leaflet\n\n>"), "{}", text(&d));
}

/// Both bells one after the other, however slow the shell's own screen is, and nothing of them stays for the shell.
#[test]
fn bells_are_heard() {
    let [high, low] = stories::FREE.to_be_bytes();
    // storeb: the length of a line; sound_effect 1 and 2; read.
    let code = [0xE2, 0x17, high, low, 0, 40, 0xF5, 0x7F, 1, 0xF5, 0x7F, 2, 0xE4, 0x0F, high, low, high, low + 0x80];
    let mut world = Fake::new();
    world.put("/games/story", Kind::Folder, b"");
    world.put("/games/story/Bells.z3", Kind::Game, &stories::story(3, &code, &[]));
    let mut d = Desk::new(world, "/home", 80);
    d.shell.set_screen(80);
    d.shell.text("run bells\n");
    let mut heard = Vec::new();
    for ms in 0..2000 {
        d.turn();
        heard.extend(d.shell.take_tick().filter(|t| matches!(t, Tick::Bell(_))).map(|t| (ms, t)));
    }
    assert!(matches!(heard[..], [(a, Tick::Bell(true)), (b, Tick::Bell(false))] if b >= a + 200), "{heard:?}");
    key(&mut d, ESCAPE);
    is_over(&mut d);
}
