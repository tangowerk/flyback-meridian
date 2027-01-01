//! Writes the programs of our own for the Mega Drive into a folder: `cargo run -p flyback-emu-check --example programs -- FOLDER`

use flyback_emu_check::megadrive;

fn main() {
    let Some(folder) = std::env::args().nth(1) else { return eprintln!("programs FOLDER") };
    for (name, data) in [("heavy.md", megadrive::heavy(b"U  ")), ("heavy50.md", megadrive::heavy(b"E  ")), ("probe.md", megadrive::probe(b"E  ", false)), ("laced.md", megadrive::probe(b"U  ", true))] {
        if let Err(e) = std::fs::write(format!("{folder}/{name}"), data) {
            eprintln!("{folder}/{name}: {e}");
        }
    }
}
