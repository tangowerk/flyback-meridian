#![allow(dead_code, reason = "not every test needs all of it")]

use luneo_beam_story::{Key, Player, Screen, Want};
use std::collections::BTreeMap;

/// A player with a shelf for its states.
pub struct Table {
    pub player: Player,
    pub shelf: BTreeMap<String, Vec<u8>>,
    pub now: u64,
    pub over: Option<Want>,
    pub rows: Vec<String>,
    pub cursor: Option<(usize, usize)>,
}

impl Table {
    pub fn new(file: Vec<u8>, columns: usize, rows: usize) -> Self {
        let player = Player::new(file, columns, rows, 7, 0).expect("a story");
        let mut table = Self { player, shelf: BTreeMap::new(), now: 0, over: None, rows: Vec::new(), cursor: None };
        table.run();
        table
    }

    /// Until it wants something from a person.
    pub fn run(&mut self) {
        for _ in 0..2000 {
            self.turn();
            if self.over.is_some() || self.player.is_waiting() {
                return self.look();
            }
        }
        panic!("it never asks for anything");
    }

    pub fn turn(&mut self) {
        self.now += 1000;
        match self.player.turn(self.now, 5000) {
            Some(Want::Store { name, state }) => {
                self.shelf.insert(name.clone(), state);
                self.player.stored(&name, Ok(()));
            }
            Some(Want::Fetch { name }) => self.player.fetched(self.shelf.get(&name).cloned().ok_or("there is none".to_string())),
            Some(over) => self.over = Some(over),
            None => (),
        }
    }

    pub fn look(&mut self) {
        if let Some(cells) = self.player.look() {
            self.rows = Screen::rows_of(&cells).iter().map(|r| r.trim_end().to_string()).collect();
            self.cursor = cells.cursor;
        }
    }

    pub fn key(&mut self, key: Key) {
        self.player.key(key).map(|w| self.over = Some(w)).unwrap_or_default();
        // Storing is wanted by a key, too.
        match self.over.take() {
            Some(Want::Store { name, state }) => {
                self.shelf.insert(name.clone(), state);
                self.player.stored(&name, Ok(()));
            }
            Some(Want::Fetch { name }) => self.player.fetched(self.shelf.get(&name).cloned().ok_or("there is none".to_string())),
            other => self.over = other,
        }
        self.run();
    }

    pub fn say(&mut self, line: &str) {
        line.chars().for_each(|c| self.key(Key::Char(c)));
        self.key(Key::Enter);
    }

    pub fn text(&self) -> String {
        self.rows.join("\n").trim_end().to_string()
    }

    pub fn has(&self, words: &str) {
        assert!(self.text().contains(words), "no {words:?} in\n{}", self.text());
    }
}

/// A story of one's own. Changeable: 256 bytes from [`FREE`]. The dictionary is empty, routines begin at [`ROUTINE`].
pub const FREE: u16 = 0x300;
pub const CODE: usize = 0x480;
pub const ROUTINE: usize = 0x800;

pub fn story(version: u8, code: &[u8], routine: &[u8]) -> Vec<u8> {
    let mut file = vec![0; 0x1000];
    file[0] = version;
    file[0x12..0x18].copy_from_slice(b"261231");
    for (at, word) in [(4, 0x480), (6, CODE as u16), (8, 0x400), (0xA, 0x220), (0xC, 0x40), (0xE, 0x400), (0x18, 0x2C0)] {
        file[at..at + 2].copy_from_slice(&word.to_be_bytes());
    }
    file[0x401] = 9;
    file[CODE..CODE + code.len()].copy_from_slice(code);
    file[ROUTINE..ROUTINE + routine.len()].copy_from_slice(routine);
    file
}

/// Asks for a line, saves, says which move it is, and loads: for ever.
pub fn moves() -> Vec<u8> {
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

/// Zork, if somebody has fetched it: `scripts/stories.sh`.
pub fn zork(n: usize) -> Option<Vec<u8>> {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/stories/games");
    let file = std::fs::read(folder.join(format!("Zork {}.z3", "I".repeat(n)))).ok();
    if file.is_none() {
        eprintln!("left out: Zork isn't there, scripts/stories.sh fetches it");
    }
    file
}
