//! What a person sees and does.

mod common;
use common::{FREE, Table, story, zork};
use luneo_beam_story::{Key, Player, Want};

/// Asks for a line, saves, says which move it is, and loads: for ever.
fn moves() -> Vec<u8> {
    let [high, low] = FREE.to_be_bytes();
    let read = [0xE4, 0x0F, high, low, high, low + 0x80];
    let mut code = vec![0xE2, 0x17, high, low, 0, 40]; // storeb: the length of a line
    code.extend([0x95, 0x13, 0xE5, 0x7F, b'>']); // inc g3, print_char
    code.extend(read);
    code.extend([0xB5, 0xC2, 0xE6, 0xBF, 0x13, 0xBB, 0xB6, 0xC2]); // save, print_num g3, new_line, restore
    let back = -(code.len() as i16 - 6 + 1);
    code.push(0x8C);
    code.extend(back.to_be_bytes());
    story(3, &code, &[])
}

#[test]
fn saves_under_a_name_and_loads() {
    let mut table = Table::new(moves(), 60, 24);
    table.say("first");
    table.has("Save under which name? [1]");
    table.say("cave");
    // Back where it was: it says the number again and wants to load once more.
    table.has("1\n\nSaved: cave\nGo back to which one? [cave]");
    table.key(Key::Escape);
    table.say("second");
    table.has("Save under which name? [cave]");
    table.say("a/b:c");
    table.has("2\n\nSaved: a b c, cave");
    table.say("cave");
    assert_eq!(table.shelf.keys().collect::<Vec<_>>(), ["a b c", "cave"]);
    let ones = table.text().lines().filter(|l| *l == "1").count();
    assert_eq!(ones, 2, "{}", table.text());
    table.say("nothing");
    table.has("[Not loaded: there is none]");
    // The next line is the second one again.
    table.say("x");
    table.key(Key::Escape);
    table.has("\n2\n");
    // Another story doesn't take it, and neither does anybody take rubbish.
    let state = table.shelf["cave"].clone();
    let mut other = moves();
    other[3] ^= 1;
    let mut table = Table::new(other, 60, 24);
    table.shelf.insert("cave".into(), state);
    table.shelf.insert("rubbish".into(), b"FORM\xFF\xFF\xFF\xFFIFZSIFhd\xFF\xFF\xFF\xFF".to_vec());
    table.player.set_names(vec!["cave".into(), "rubbish".into()]);
    table.say("x");
    table.key(Key::Escape);
    table.say("cave");
    table.has("[Not loaded: it isn't one of this story]");
    table.say("x");
    table.key(Key::Escape);
    table.say("rubbish");
    table.has("[Not loaded: it isn't one of this story]");
}

#[test]
fn a_line_can_be_changed() {
    let mut table = Table::new(moves(), 60, 24);
    "opxn".chars().for_each(|c| table.key(Key::Char(c)));
    for key in [Key::Left, Key::Backspace, Key::Char('e'), Key::Home, Key::Delete, Key::Char('O'), Key::End, Key::Char('!')] {
        table.key(key);
    }
    table.has(">Open!");
    assert_eq!(table.cursor, Some((23, 6)));
    table.key(Key::Enter);
    table.key(Key::Escape);
    // Nothing is saved yet, so the story goes on at once. The arrow brings the line back.
    table.has("[There is no saved game yet.]");
    table.key(Key::Up);
    assert_eq!(table.rows[23], ">Open!");
    table.key(Key::Down);
    assert_eq!(table.rows[23], ">");
    // No more than fits into the story's buffer.
    (0..70).for_each(|_| table.key(Key::Char('m')));
    assert_eq!(table.rows[23].len(), 40);
}

#[test]
fn goes_on_where_it_was() {
    let mut table = Table::new(moves(), 60, 24);
    for _ in 0..3 {
        table.say("a line");
        table.key(Key::Escape);
    }
    let state = table.player.keep(false).expect("a state");
    let mut again = Player::new(moves(), 60, 24, 1, 0).unwrap();
    assert!(again.go_on(&state));
    let mut again = Table { player: again, now: 0, over: None, rows: Vec::new(), cursor: None, shelf: Default::default() };
    again.run();
    assert_eq!(again.rows, table.rows, "the screen is the same");
    again.say("x");
    again.key(Key::Escape);
    again.has("\n4\n");
    // Such a state isn't one for the story's own question.
    table.shelf.insert("cave".into(), state.clone());
    table.player.set_names(vec!["cave".into()]);
    table.say("x");
    table.key(Key::Escape);
    table.say("cave");
    table.has("[Not loaded");
    // Damaged ones are refused or harmless.
    for at in 0..state.len() {
        let mut bad = state.clone();
        bad[at] ^= 0x55;
        let mut player = Player::new(moves(), 60, 24, 1, 0).unwrap();
        player.go_on(&bad);
        (0..5).for_each(|i| _ = player.turn(i, 1000));
        player.look();
        player.go_on(&state[..at]);
    }
}

#[test]
fn pages_wait() {
    // Fifty lines, then it asks.
    let [high, low] = FREE.to_be_bytes();
    let mut code = vec![0xE2, 0x17, high, low, 0, 40];
    code.extend([0x95, 0x13, 0xE6, 0xBF, 0x13, 0xBB, 0x43, 0x13, 49, 0xC5, 0x8C, 0xFF, 0xF5]); // inc, print_num, new_line, jg g3 49 ?on, jump back
    code.extend([0xE4, 0x0F, high, low, high, low + 0x80, 0xBA]);
    let mut table = Table::new(story(3, &code, &[]), 40, 24);
    assert_eq!((table.rows[1].as_str(), table.rows[22].as_str(), table.rows[23].as_str()), ("1", "22", "[MORE]"));
    table.key(Key::Char(' '));
    assert_eq!((table.rows[1].as_str(), table.rows[23].as_str()), ("23", "[MORE]"));
    table.key(Key::Enter);
    assert_eq!((table.rows[1].as_str(), table.rows[22].as_str(), table.rows[23].as_str()), ("29", "50", ""));
    // Back and on again; whoever types is at the end at once.
    table.key(Key::PageUp);
    assert_eq!((table.rows[1].as_str(), table.cursor), ("7", None));
    table.key(Key::PageUp);
    table.key(Key::PageUp);
    assert_eq!(table.rows[1], "1");
    table.key(Key::PageDown);
    assert_eq!(table.rows[1], "23");
    table.key(Key::Char('x'));
    assert_eq!((table.rows[1].as_str(), table.rows[23].as_str()), ("29", "x"));
}

#[test]
fn zork_goes_to_the_mailbox() {
    let Some(file) = zork(1) else { return };
    let mut table = Table::new(file.clone(), 80, 25);
    assert!(table.rows[0].starts_with(" West of House") && table.rows[0].ends_with("Score: 0  Moves: 0"), "{}", table.rows[0]);
    table.has("There is a small mailbox here.");
    table.say("Open Mailbox");
    table.has("Opening the small mailbox reveals a leaflet.");
    table.say("read leaflet");
    table.has("\"WELCOME TO ZORK!");
    table.say("undo");
    table.has("[\"read leaflet\" is taken back.]");
    table.say("inventory");
    table.has("You are empty-handed.");
    // Words that are longer than a line of a narrow screen stay whole.
    table.player.resize(40, 24);
    table.look();
    table.has("There is a small mailbox here.");
    assert!(table.rows.iter().all(|r| r.chars().count() <= 40));
    table.say("take leaflet");
    table.say("save");
    table.say("mailbox");
    table.has("Ok.");
    table.say("drop leaflet");
    table.say("restore");
    table.key(Key::Enter);
    table.say("inventory");
    table.has("A leaflet");
    // Whoever quits finds what was there before.
    table.say("quit");
    table.say("y");
    assert_eq!(table.over, Some(Want::Over(None)));
    let state = table.player.keep(true).unwrap();
    let mut player = Player::new(file, 40, 24, 1, 0).unwrap();
    assert!(player.go_on(&state));
    let mut table = Table { player, now: 0, over: None, rows: Vec::new(), cursor: None, shelf: Default::default() };
    table.run();
    table.has("A leaflet");
    assert!(!table.text().contains("quit"));
    table.say("inventory");
    table.has("A leaflet");
}

#[test]
fn the_others_begin() {
    for (n, words) in [(2, "Inside the Barrow"), (3, "Endless Stair")] {
        let Some(file) = zork(n) else { return };
        let mut table = Table::new(file, 40, 24);
        while table.rows[23] == "[MORE]" {
            table.key(Key::Char(' '));
        }
        table.has(words);
        table.say("look");
        table.has(words);
    }
}
