//! A free ROM, a disk, a hard disk for it, and how that has to look in the end, for scripts/qemu-test.py. Says the sum and the rounds: harddisk FOLDER
use luneo_beam_emu_check::amiga::{Kind, ROUNDS, after_hard_disk_user, caller, disk, hard_disk, hard_disk_user, rom, scp};

fn main() {
    let folder = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder"));
    let write = |name: &str, data: &[u8]| std::fs::write(folder.join(name), data).expect("written");
    let mut image = hard_disk();
    // As large as those of real drives.
    let mut heard = scp(&disk(Kind::Writes));
    heard.resize(14 << 20, 0);
    write("heard.scp", &heard);
    write("free.rom", &rom());
    write("plain.adf", &disk(Kind::Plain));
    write("calls.adf", &caller());
    write("user.adf", &hard_disk_user());
    write("work.hdf", &image);
    let sum = after_hard_disk_user(&mut image);
    write("after.hdf", &image);
    println!("{sum:08X} {ROUNDS:08X}");
}
