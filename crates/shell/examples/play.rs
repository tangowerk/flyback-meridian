//! Runs lines in a made-up world and prints the transcript as text:
//! `cargo run -p luneo-beam-shell --example play -- "ls /games/c64" "run gal" "volume = 30"`.
//! Words that are a button stand for it: `+up`, `+down`, `+left`, `+right`, `+ok`, `+back`. `+freeze`: the game is frozen.
#[path = "../tests/common/mod.rs"]
mod common;

use common::{Desk, Fake, whole};
use luneo_beam_shell::Button;

fn main() {
    let mut desk = Desk::new(Fake::new(), "/", 40);
    for line in std::env::args().skip(1) {
        match line.as_str() {
            "+up" => desk.push(Button::Up),
            "+down" => desk.push(Button::Down),
            "+left" => desk.push(Button::Left),
            "+right" => desk.push(Button::Right),
            "+ok" => desk.push(Button::Ok),
            "+back" => desk.push(Button::Back),
            "+freeze" if desk.world.guest.is_some() => {
                desk.world.freeze();
                desk.settle();
            }
            line => {
                desk.run(line);
            }
        }
    }
    println!("{}", whole(desk.shell.transcript(), desk.columns));
    if let Some(name) = desk.focus() {
        println!("focus: {name}");
    }
}
