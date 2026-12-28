//! Prints the hash of every scenario, in the form of expected.txt.

fn main() {
    let threads: Vec<_> = luneo_beam_emu_check::SCENARIOS.map(|(name, run)| (name, std::thread::spawn(run))).into();
    for (name, thread) in threads {
        println!("{name} {:016x}", thread.join().expect(name));
    }
}
