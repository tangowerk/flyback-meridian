//! Writes PROBE as a disk, for scripts/qemu-test.py: image FILE
fn main() {
    let file = std::env::args().nth(1).expect("a file");
    std::fs::write(file, luneo_beam_emu_check::image(3000)).expect("written");
}
