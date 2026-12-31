//! With the ROM of a Quadra 800 and CDs of Apple's, which aren't here: from the files in QUADRA_ROM, QUADRA_CD_753 and QUADRA_CD_81, or
//! mac/roms/quadra800-F1ACAD13.rom, mac/cd/system-7.5.3.iso and mac/cd/macos-8.1.iso in the folder for private files, ~/.local/share/luneo-beam.
//! Without them these tests say so and are over.

use std::fs::File;
use std::os::unix::fs::FileExt;

use luneo_beam_quadra::{Asked, Quadra, TICKS};

fn private(name: &str, usual: &str) -> Option<File> {
    let usual = || Some(std::env::var("HOME").ok()? + "/.local/share/luneo-beam/mac/" + usual);
    let path = std::env::var(name).ok().or_else(usual)?;
    let file = File::open(&path).ok();
    if file.is_none() {
        println!("skipped: no {path}, {name} can say another one");
    }
    file
}

fn rom() -> Option<Vec<u8>> {
    let mut rom = vec![0; 1 << 20];
    private("QUADRA_ROM", "roms/quadra800-F1ACAD13.rom")?.read_exact_at(&mut rom, 0).unwrap();
    Some(rom)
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

/// Runs for so many seconds at most, with this CD, until that is true.
fn until(q: &mut Quadra, cd: &File, seconds: u64, is_there: impl Fn(&Quadra) -> bool) {
    assert!(run(q, cd, seconds, is_there), "not there after {seconds} s, at {:x} {:x?}", q.cpu.pc(), &q.cpu.mem[0x828..0x834]);
}

fn run(q: &mut Quadra, cd: &File, seconds: u64, is_there: impl Fn(&Quadra) -> bool) -> bool {
    for i in 0..seconds * 1000 {
        q.run(TICKS / 1000);
        while let Some((_, asked)) = q.asked() {
            let data = match asked {
                Asked::Read { from, len } => {
                    let mut data = vec![0; *len];
                    cd.read_exact_at(&mut data, from * 512).unwrap();
                    Some(data)
                }
                Asked::Write { .. } => None,
            };
            q.answer(data);
        }
        if i % 250 == 0 && is_there(q) {
            return true;
        }
    }
    false
}

/// The Finder: a line below the menu bar, words in that, and a white window.
fn is_finder(q: &Quadra) -> bool {
    let (_, words, _) = count(q, 40..260, 1..18);
    let (_, line, _) = count(q, 10..630, 19..20);
    let (window, _, _) = count(q, 20..400, 40..180);
    words > 100 && line > 610 && window > 20_000
}

fn starts_from(cd: File) {
    let Some(rom) = rom() else { return };
    let mut q = Quadra::new(&rom, 32 << 20, 40).unwrap();
    q.attach(3, true, cd.metadata().unwrap().len() / 512);
    until(&mut q, &cd, 100, is_finder);
    // The mouse goes where it is pushed.
    let at = |q: &Quadra| [0x82A, 0x828].map(|i| u16::from_be_bytes([q.cpu.mem[i], q.cpu.mem[i + 1]]));
    until(&mut q, &cd, 10, |q| at(q)[0] < 40);
    // From a state another one goes on exactly as this one.
    let state = saved(&mut q);
    println!("a state has {} KB", state.len() >> 10);
    let mut other = Quadra::new(&rom, 32 << 20, 40).unwrap();
    assert!(!other.restore(&state, &[None; 7]), "without its disk");
    let mut drives = [None; 7];
    drives[3] = Some((true, cd.metadata().unwrap().len() / 512));
    assert!(other.restore(&state, &drives));
    for q in [&mut q, &mut other] {
        q.cpu.bus.adb.mouse(5, 5, false);
        run(q, &cd, 2, |_| false);
    }
    assert!(saved(&mut q) == saved(&mut other));
    let before = at(&q);
    q.cpu.bus.adb.mouse(20, 0, false);
    until(&mut q, &cd, 5, |q| at(q)[0] > before[0] + 10);
    assert_eq!(at(&q)[1], before[1]);
}

#[test]
fn starts_system_7_5_3() {
    if let Some(cd) = private("QUADRA_CD_753", "cd/system-7.5.3.iso") {
        starts_from(cd);
    }
}

#[test]
fn starts_mac_os_8_1() {
    if let Some(cd) = private("QUADRA_CD_81", "cd/macos-8.1.iso") {
        starts_from(cd);
    }
}

fn saved(q: &mut Quadra) -> Vec<u8> {
    let mut out = Vec::new();
    assert!(q.save(&mut out, usize::MAX));
    out
}
