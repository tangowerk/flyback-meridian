//! Plays a story on the PC: `story FILE [COLUMNS ROWS] < LINES` types the lines and prints the screen after each of them.
//! `story --all FILE` prints everything that is said, for the test programs.

use luneo_beam_story::{Key, Player, Screen, Want};
use std::io::BufRead;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let all = args.first().is_some_and(|a| a == "--all");
    if all {
        args.remove(0);
    }
    let Some(path) = args.first() else { return eprintln!("story [--all] FILE [COLUMNS ROWS]") };
    let size = |n: usize, usual| args.get(n).and_then(|a| a.parse().ok()).unwrap_or(usual);
    let file = std::fs::read(path).expect("a file");
    let mut player = Player::new(file, size(1, 80), size(2, if all { 200 } else { 25 }), 1, 0).expect("a story");
    let mut lines = std::io::stdin().lock().lines().map_while(Result::ok);
    let mut now = 0;
    loop {
        now += 10_000;
        match player.turn(now, 5000) {
            Some(Want::Over(why)) => {
                print(&mut player);
                return println!("over: {why:?}");
            }
            Some(Want::Store { name, .. }) => player.stored(&name, Err("not here".into())),
            Some(Want::Fetch { .. }) => player.fetched(Err("not here".into())),
            None => (),
        }
        if player.is_waiting() {
            print(&mut player);
            let Some(line) = lines.next() else { return };
            line.chars().for_each(|c| _ = player.key(Key::Char(c)));
            player.key(Key::Enter);
        }
    }
}

fn print(player: &mut Player) {
    if let Some(cells) = player.look() {
        Screen::rows_of(&cells).iter().for_each(|r| println!("|{}", r.trim_end()));
        println!("---- cursor {:?}", cells.cursor);
    }
}
