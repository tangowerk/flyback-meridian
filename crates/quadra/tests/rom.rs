//! With the ROM of a Quadra 800, which isn't here: from the file in QUADRA_ROM, or mac/roms/quadra800-F1ACAD13.rom in the folder for private
//! files, ~/.local/share/luneo-beam. Without it these tests say so and are over.

use luneo_beam_quadra::{Quadra, TICKS};

fn rom() -> Option<Vec<u8>> {
    let usual = || Some(std::env::var("HOME").ok()? + "/.local/share/luneo-beam/mac/roms/quadra800-F1ACAD13.rom");
    let file = std::env::var("QUADRA_ROM").ok().or_else(usual)?;
    let rom = std::fs::read(&file).ok();
    if rom.is_none() {
        println!("skipped: no {file}, QUADRA_ROM can say another one");
    }
    rom
}

/// The points in this rectangle that are white and black, of all.
fn count(q: &Quadra, x: std::ops::Range<usize>, y: std::ops::Range<usize>) -> (usize, usize, usize) {
    let (w, _, p) = q.picture();
    let points = y.flat_map(|y| x.clone().map(move |x| y * w + x)).map(|i| p[i] & 0xFF_FFFF);
    points.fold((0, 0, 0), |(white, black, all), p| (white + (p == 0xFF_FFFF) as usize, black + (p == 0) as usize, all + 1))
}

#[test]
fn asks_for_a_disk() {
    let Some(rom) = rom() else { return };
    let mut q = Quadra::new(&rom, 8 << 20, 30).unwrap();
    // Its own tests of the chips and of memory, a while for hard disks that are slow to start, then the disk with a question mark.
    q.run(24 * TICKS);
    assert!(!q.cpu.is_halted());
    let (w, h, _) = q.picture();
    assert_eq!((w, h), (640, 480));
    // A grey made of black and white around it, and the disk blinks: mostly white in there.
    let (white, black, all) = count(&q, 100..200, 200..300);
    assert_eq!((white, black), (all / 2, all / 2));
    let (white, black, _) = count(&q, 304..336, 224..256);
    assert!(white > 600 && black > 100, "{white} {black}");
}
