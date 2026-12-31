//! Somebody finds the computer that likes to play.

mod common;

use common::{Desk, Fake};
use luneo_beam_home::{Page, Tick};
use luneo_beam_shell::Key;

fn desk(columns: usize) -> Desk {
    let mut d = Desk::new(Fake::new(), "/home", columns);
    d.shell.set_rows(24, 25);
    d
}

fn page(d: &Desk) -> Option<&Page> {
    d.shell.transcript().whole_page().map(|(_, p)| p)
}

fn sight(d: &Desk) -> String {
    page(d).map_or(String::new(), |p| p.rows.iter().map(|r| r.line.iter().map(|s| s.text.as_str()).collect::<String>() + "\n").collect())
}

fn key(d: &mut Desk, key: Key) {
    d.shell.press_key(key, false, false, false);
}

/// One turn. Nothing is ever wider than the screen, or cut off there.
fn turn(d: &mut Desk) {
    d.turn();
    let most = d.columns;
    if let Some(page) = page(d) {
        assert!(page.rows.iter().all(|r| r.line.iter().map(|s| s.text.as_str()).collect::<String>().trim_end().chars().count() < most), "{}", sight(d));
    }
}

fn go(d: &mut Desk, ms: usize) {
    (0..ms).for_each(|_| turn(d));
}

/// Until this is there. Turns it took.
fn until(d: &mut Desk, words: &str) -> usize {
    for n in 0..200_000 {
        if sight(d).replace('\n', " ").replace("  ", " ").contains(words) {
            return n;
        }
        turn(d);
    }
    panic!("no {words} in\n{}", sight(d));
}

/// Until it asks for something. With `hurry` somebody drums on the space bar.
fn until_asked(d: &mut Desk, hurry: bool) {
    for n in 0..400_000 {
        if !d.shell.is_busy() {
            return;
        }
        if hurry && n % 5 == 0 {
            d.shell.text(" ");
        }
        turn(d);
    }
    panic!("never waits:\n{}", sight(d));
}

fn enter(d: &mut Desk, words: &str) {
    until_asked(d, true);
    // What the drumming left there.
    (0..26).for_each(|_| key(d, Key::Backspace { word: false }));
    d.shell.text(words);
    key(d, Key::Enter);
    turn(d);
}

/// Up to the choice of a game.
fn inside(columns: usize) -> Desk {
    let mut d = desk(columns);
    d.shell.text("joshua\n");
    go(&mut d, 10);
    enter(&mut d, "no");
    until_asked(&mut d, true);
    assert!(sight(&d).contains("SHALL WE PLAY A GAME?"), "{}", sight(&d));
    d
}

/// Types it once it is asked, and waits for the answer.
fn talk(d: &mut Desk, all: &[(&str, &str)], hurry: bool) {
    for (words, answer) in all {
        until_asked(d, hurry);
        (0..26).for_each(|_| key(d, Key::Backspace { word: false }));
        d.shell.text(words);
        key(d, Key::Enter);
        until(d, answer);
    }
}

fn is_left(d: &mut Desk) {
    go(d, 12_000);
    assert!(page(d).is_none() && !d.shell.is_busy());
    assert_eq!(d.run("echo still here"), "still here");
}

const TO_WAR: [(&str, &str); 5] = [("war", "STILL THE WAR?"), ("yes", "WHO ARE YOU?"), ("1", "NAME A CITY"), ("moscow", "AND ANOTHER"), ("", "CITIES LIT")];
const END: &str = "HOW ABOUT A NICE GAME OF CHESS?";

#[test]
fn all_of_it_without_hurry() {
    for columns in [40, 80] {
        let mut d = desk(columns);
        d.shell.text("wopr\n");
        go(&mut d, 500);
        let early = sight(&d).len();
        assert!(early > 5 && !sight(&d).contains("CONNECT"), "it comes slowly: {}", sight(&d));
        assert!(matches!(d.shell.take_tick(), Some(Tick::Letter(_) | Tick::Line | Tick::Key)));
        let start = d.now;
        until(&mut d, "CONNECT 300");
        talk(&mut d, &[("david", "NOBODY OF THAT NAME."), ("help games", "AFTER HIS SON"), ("list games", "GLOBAL THERMONUCLEAR WAR"), ("joshua", "GREETINGS, PROFESSOR FALKEN."), ("yes", "SHALL WE PLAY A GAME?")], false);
        talk(&mut d, &[("list", "CONVOY IN FOG"), ("golf", "ISN'T ON THE LIST"), ("chess", "BORROWED"), ("global thermonuclear war", "STILL THE WAR?"), ("no", "WHO ARE YOU?"), ("3", "ONE OR TWO")], false);
        talk(&mut d, &[("soviet union", "NAME A CITY"), ("atlantis", "SLEEP TONIGHT"), ("moscow", "THAT IS YOURS"), ("seattle", "AND ANOTHER"), ("seattle", "ONCE IS ENOUGH"), ("las vegas", "FLYING")], false);
        until(&mut d, "CITIES LIT 0");
        // It finds sign after sign and would come to it by itself.
        until(&mut d, "CODE");
        go(&mut d, 100);
        talk(&mut d, &[("chess", "AFTER THIS ONE"), ("stop", "HAS WON"), ("xyz", "I HEAR YOU")], false);
        until(&mut d, "ONE SIGN IS MISSING");
        until(&mut d, "GAME 1 ");
        until(&mut d, "GAME 60");
        until(&mut d, "NOBODY HAS WON ONE");
        let took: Vec<usize> = ["BY MISTAKE", "ON A TUESDAY", "ALL OF THEM"].map(|p| until(&mut d, p)).into();
        assert!(took[1] > took[2], "faster and faster: {took:?}");
        until(&mut d, "THE ONLY WINNING MOVE IS NOT TO PLAY.");
        until(&mut d, END);
        until_asked(&mut d, false);
        talk(&mut d, &[("yes", "THE COAT.")], false);
        until(&mut d, "NOTHING TO DO WITH THIS.");
        let long = (d.now - start) / 1_000_000;
        println!("{columns} columns: {long} s without the time to type");
        assert!((90..300).contains(&long), "{long} s");
        is_left(&mut d);
    }
}

/// Somebody drums on the space bar all the time. Still each poll shows one picture at most: no plan and no game is passed over.
#[test]
fn a_hurry_skips_no_picture() {
    let mut d = inside(40);
    talk(&mut d, &TO_WAR, true);
    talk(&mut d, &[("tic-tac-toe", "HOW MANY PLAYERS"), ("0", "GAME 1 ")], true);
    let start = d.now;
    let mut seen = Vec::new();
    for n in 0..200_000 {
        if n % 2 == 0 {
            d.shell.text(" ");
        }
        turn(&mut d);
        let all = sight(&d);
        let title = all.lines().next().unwrap_or_default().trim().to_string();
        if (title.starts_with("GAME") || all.contains("MINUTE")) && seen.last() != Some(&title) {
            seen.push(title);
        }
        if all.contains("A STRANGE GAME.") {
            break;
        }
    }
    let games: Vec<_> = (2..=60).map(|n| format!("GAME {n}")).collect();
    assert!(games.iter().all(|g| seen.contains(g)), "{seen:?}");
    assert_eq!(seen.iter().filter(|s| !s.starts_with("GAME")).count(), 12, "{seen:?}");
    assert!(d.now - start < 30_000_000, "{} ms", (d.now - start) / 1000);
}

/// Plays until the board is full, always on the first free square. It must not lose.
fn play(d: &mut Desk) {
    for _ in 0..200_000 {
        // Of this game, not of one before it that is still in sight.
        let all = sight(d);
        let this = all.rsplit("YOU ARE X").next().unwrap_or_default();
        if ["THREE FOR ME", "FULL, AND"].iter().any(|w| this.contains(w)) {
            return;
        }
        if !d.shell.is_busy() {
            (0..26).for_each(|_| key(d, Key::Backspace { word: false }));
            key(d, Key::Down { shift: false });
            key(d, Key::Enter);
        }
        turn(d);
    }
    panic!("never ends:\n{}", sight(d));
}

#[test]
fn every_way_through() {
    let mut d = inside(80);
    talk(&mut d, &[("tic tac toe", "YOU ARE X"), ("z9", "STILL FREE")], true);
    play(&mut d);
    until(&mut d, "WHICH ONE?");
    talk(&mut d, &TO_WAR, true);
    until(&mut d, "CODE");
    talk(&mut d, &[("tictactoe", "HOW MANY PLAYERS"), ("1", "YOU ARE X")], true);
    play(&mut d);
    until(&mut d, "I TAKE BOTH CHAIRS");
    until(&mut d, END);
    talk(&mut d, &[("no", "OUT OF THE WINDOW")], true);
    is_left(&mut d);
    let mut d = inside(80);
    talk(&mut d, &[("no", "ANOTHER NIGHT")], true);
    is_left(&mut d);
}

#[test]
fn after_five_wrong_names_it_hangs_up() {
    for columns in [40, 80] {
        let mut d = desk(columns);
        d.shell.text("wopr\n");
        go(&mut d, 10);
        talk(&mut d, &[("a", "NOBODY OF THAT NAME."), ("help", "FOR GAMES ONLY"), ("b", "THAT NAME."), ("", "THAT NAME."), ("falken", "THAT NAME."), ("c", "LINE DROPPED.")], true);
        is_left(&mut d);
    }
}

#[test]
fn arrows_offer_what_can_be_said() {
    let mut d = inside(40);
    (0..2).for_each(|_| key(&mut d, Key::Down { shift: false }));
    turn(&mut d);
    assert!(sight(&d).contains("GLOBAL THERMONUCLEAR WAR"), "{}", sight(&d));
    key(&mut d, Key::Enter);
    until(&mut d, "STILL THE WAR?");
}

#[test]
fn escape_ends_it_everywhere() {
    let escape = |mut d: Desk, leave: Key, what: &str| {
        key(&mut d, leave);
        (0..5).for_each(|_| d.turn());
        assert!(page(&d).is_none(), "{what}");
        assert_eq!(d.run("echo ok"), "ok", "{what}");
    };
    for wait in [0, 5, 700, 3000, 9000] {
        let mut d = desk(80);
        d.shell.text("wopr\n");
        while page(&d).is_none() {
            d.turn();
        }
        go(&mut d, wait);
        escape(d, Key::Escape, &format!("{wait} ms"));
    }
    for (n, words) in ["MINUTE 3", "REHEARSAL", "CODE", "ONE SIGN IS", "GAME 7", "GAME 60", "BY MISTAKE", "ALL OF THEM", "STRANGE", END].into_iter().enumerate() {
        let mut d = inside(80);
        talk(&mut d, &TO_WAR, true);
        until(&mut d, words);
        escape(d, if n % 2 == 0 { Key::Escape } else { Key::Ctrl('c') }, words);
    }
}

/// The same time and the same keys: the same night.
#[test]
fn nothing_is_left_to_chance() {
    let night = || {
        let mut d = inside(80);
        talk(&mut d, &TO_WAR, true);
        until(&mut d, "CODE");
        go(&mut d, 5000);
        let code = sight(&d);
        until(&mut d, "GAME 5 ");
        code + &sight(&d)
    };
    assert_eq!(night(), night());
}

#[test]
fn nobody_is_told_of_it() {
    let mut d = desk(80);
    let help = d.run("help").to_lowercase();
    assert!(["joshua", "wopr"].iter().all(|n| !help.contains(n)));
    assert!(d.run("help joshua").contains("joshua"), "as with any word it doesn't know");
    // A script, a pipe or somebody's program gets the answer of a name that isn't there.
    let unknown = d.run("joshue").replace("joshue", "joshua");
    assert_eq!(d.run("joshua | cat"), unknown);
    assert!(d.shell.exec("joshua"));
    d.settle();
    assert!(page(&d).is_none());
}
