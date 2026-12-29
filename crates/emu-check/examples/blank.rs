//! Writes the image of an empty disk: `blank FILE [NAME]`, unformatted without a name.

use luneo_beam_emu::{System, blank_disk};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, name @ ..] = &args[..] else { return eprintln!("blank FILE [NAME]") };
    let system = System::of_file(file).expect("a file of a system");
    std::fs::write(file, blank_disk(system, name.first().map(|n| &n[..])).expect("a system with disks")).unwrap();
}
