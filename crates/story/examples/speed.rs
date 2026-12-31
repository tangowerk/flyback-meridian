//! How long a turn takes: `speed FILE...`, with the first commands of an adventure.

use luneo_beam_story::{Key, Player};
use std::time::Instant;

fn main() {
    for path in std::env::args().skip(1) {
        let file = std::fs::read(&path).expect("a file");
        let begun = Instant::now();
        let mut player = Player::new(file, 80, 25, 1, 0).expect("a story");
        println!("{path}: begins in {:?}", begun.elapsed());
        let (mut turns, mut all, mut longest, mut drawn) = (0u32, 0, 0, 0);
        for line in ["open mailbox", "read leaflet", "look", "inventory", "go north", "undo", "go south"].repeat(20) {
            line.chars().for_each(|c| _ = player.key(Key::Char(c)));
            player.key(Key::Enter);
            loop {
                let begun = Instant::now();
                player.turn(turns.into(), 1000);
                let took = begun.elapsed().as_nanos();
                (turns, all, longest) = (turns + 1, all + took, longest.max(took));
                if player.is_waiting() {
                    let begun = Instant::now();
                    player.look();
                    drawn = drawn.max(begun.elapsed().as_nanos());
                    if player.key(Key::End).is_none() && player.is_waiting() {
                        break;
                    }
                }
            }
        }
        println!("  {turns} turns of 1000, {} ns each, the longest {longest}; a picture at most {drawn}", all / turns as u128);
    }
}
