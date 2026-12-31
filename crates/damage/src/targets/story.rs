//! Text adventures: a story is a whole program of somebody else, and a state may come from another interpreter.

use super::{Input, KB, MB, pieces};
use crate::{Target, table};
use luneo_beam_story::{Key, Player, Want};

pub const ALL: &[Target] = &[
    Target { name: "story", seeds: stories, run: story, longest: 40 * KB, memory: 12 * MB, cases: 1000 },
    Target { name: "story-state", seeds: states, run: state, longest: 8 * KB, memory: 12 * MB, cases: 3000 },
];

/// The screen, then the file, and what is typed: lines, with keys as numbers below 32.
fn stories() -> Vec<Vec<u8>> {
    let typed = b"look\nsave\na\nrestore\na\n\x01\x02undo\nrestart\ny\n\x03\x04\x05x\x06\x07\x08\nall\n";
    let files = [&include_bytes!("../../../story/tests/czech.z3")[..], include_bytes!("../../../story/tests/czech.z4"), include_bytes!("../../../story/tests/czech.z5"), include_bytes!("../../../story/tests/czech.z8"), include_bytes!("../../../story/tests/praxix.z5"), &table::moves()];
    let mut all: Vec<Vec<u8>> = files.iter().map(|f| [&[60, 20][..], &pieces(&[f]), typed].concat()).collect();
    // A window above, a call, a table, a random number: little ones, in which each byte counts.
    for (version, code, routine) in [
        (5, &[0xEB, 0x7F, 1, 0xEA, 0x7F, 3, 0xEF, 0x5F, 2, 2, 0xE5, 0x7F, 65, 0xBA][..], &[][..]),
        (5, &[0xE0, 0x1F, 0x02, 0x00, 7, 0x10, 0xE6, 0xBF, 0x10, 0xE7, 0x7F, 9, 0x11, 0xBA], &[2, 0x54, 1, 1, 0, 0xAB, 0]),
        (4, &[0xF6, 0x53, 1, 5, 0x02, 0x00, 0x10, 0xBA], &[0, 0xB0]),
        (3, &[0x8D, 0x02, 0x00, 0x8C, 0xFF, 0xFC], &[]),
    ] {
        all.push([&[40, 10][..], &pieces(&[&table::story(version, code, routine)]), typed].concat());
    }
    all
}

fn key(byte: u8) -> Key {
    let keys = [Key::Escape, Key::Up, Key::PageUp, Key::F(1), Key::PageDown, Key::Down, Key::Home, Key::End, Key::Delete, Key::Backspace, Key::Enter, Key::Left, Key::Right, Key::F(12)];
    if byte < 32 { keys[byte as usize % keys.len()] } else { Key::Char(char::from(byte)) }
}

/// What the shell does with it, for a while.
fn play(player: &mut Player, typed: &mut Input) {
    let mut shelf: Option<Vec<u8>> = None;
    let mut serve = |player: &mut Player, want: Option<Want>| {
        match want {
            Some(Want::Store { name, state }) => {
                shelf = Some(state);
                player.stored(&name, Ok(()));
            }
            Some(Want::Fetch { .. }) => player.fetched(shelf.clone().ok_or_else(|| "there is none".to_string())),
            Some(Want::Over(_)) => return false,
            None => (),
        }
        true
    };
    for turn in 0..400 {
        let want = player.turn(turn * 50_000, 1500);
        if !serve(player, want) {
            break;
        }
        if player.is_waiting() {
            if typed.is_empty() {
                break;
            }
            let byte = typed.byte();
            let want = player.key(if byte == b'\n' { Key::Enter } else { key(byte) });
            if !serve(player, want) {
                break;
            }
        }
        if turn % 40 == 39 {
            player.resize(20 + turn as usize % 61, 5 + turn as usize % 21);
        }
        if let Some(cells) = player.look() {
            assert_eq!(cells.cells.len(), cells.columns * cells.rows);
        }
        _ = player.bleeps();
    }
    if let Some(state) = player.keep(false) {
        // What was kept can be read again.
        assert!(player.go_on(&state), "its own state isn't one");
    }
}

fn story(data: &[u8]) {
    let mut input = Input(data);
    let (columns, rows) = (input.byte().clamp(20, 80), input.byte().clamp(5, 25));
    let file = input.piece().to_vec();
    if let Ok(mut player) = Player::new(file, columns.into(), rows.into(), 7, 0) {
        assert!(player.identity().len() < 40);
        play(&mut player, &mut input);
    }
}

fn moves() -> Player {
    let mut player = Player::new(table::moves(), 60, 20, 7, 0).unwrap();
    (0..10).for_each(|n| _ = player.turn(n, 5000));
    player
}

fn states() -> Vec<Vec<u8>> {
    let mut player = moves();
    for c in "a word".chars() {
        _ = player.key(Key::Char(c));
    }
    let named = player.key(Key::Enter).or_else(|| (0..10).find_map(|n| player.turn(100 + n, 5000)));
    let mut all = Vec::new();
    // It asks for a name first.
    if named.is_none() && let Some(Want::Store { state, .. }) = player.key(Key::Enter) {
        all.push(state);
    }
    all.extend(player.keep(false));
    assert!(!all.is_empty());
    all.iter().map(|state| [&pieces(&[state])[..], b"b\n\nc\n"].concat()).collect()
}

fn state(data: &[u8]) {
    let mut input = Input(data);
    let file = input.piece();
    let mut player = moves();
    _ = player.go_on(file);
    play(&mut player, &mut input);
}
