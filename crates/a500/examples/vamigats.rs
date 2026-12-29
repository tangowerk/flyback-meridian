//! Compares pictures with those of a local copy of vAmigaTS (github.com/dirkwhoffmann/vAmigaTS, not part of this repository):
//! `vamigats KICKSTART FOLDER [PART OF A PATH] [--out DIR]`. All processors but two work on it.

use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use luneo_beam_a500::{
    Amiga, Config, DISK_SIZE, Disk,
    denise::{HEIGHT, PARTS, WIDTH},
};

const W: usize = 716;
/// Their pictures begin a little further to the right.
const LEFT: usize = 2;

fn scripts(dir: &Path, all: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        if path.is_dir() {
            scripts(&path, all);
        } else if path.extension().is_some_and(|e| e == "retrosh") {
            all.push(path);
        }
    }
}

/// The names in the scripts are those of copies: the disk is beside the script, for all kinds of machine the same one.
fn disk_of(script: &Path) -> Option<Vec<u8>> {
    let stem = script.file_stem()?.to_str()?;
    let short = ["_ocs", "_ecs", "_plus", "_OCS", "_ECS"].iter().find_map(|end| stem.strip_suffix(end)).unwrap_or(stem);
    [stem, short].iter().find_map(|name| fs::read(script.with_file_name(format!("{name}.adf"))).ok()).or_else(|| {
        let mut disks = fs::read_dir(script.parent()?).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "adf"));
        let disk = disks.next()?;
        disks.next().is_none().then(|| fs::read(disk).ok())?
    })
}

enum Result {
    Skipped(&'static str),
    /// Pixels that differ, lines with such pixels, the first line.
    Compared(usize, usize, usize),
}

/// A machine of this kind up to where it is about to read from the disk: so far it is the same for all of them.
fn started(rom: &[u8], config: Config, disk: Arc<[u8]>, kept: &Kept) -> (Amiga, u32) {
    let mut kept = kept.lock().unwrap();
    if !kept.iter().any(|k| k.0 == config) {
        let mut amiga = Amiga::new(config, rom);
        amiga.board.drives[0].insert(Some(vec![0; DISK_SIZE].into()));
        let (mut before, mut pictures) = (amiga.clone(), 0);
        while !amiga.board.drives[0].motor {
            before = amiga.clone();
            amiga.run_picture();
            pictures += 1;
        }
        kept.push((config, before, pictures.max(1) - 1));
    }
    let (_, amiga, pictures) = kept.iter().find(|k| k.0 == config).unwrap();
    let (mut amiga, pictures) = (amiga.clone(), *pictures);
    amiga.board.drives[0].disk = Some(Disk::Sectors(disk));
    (amiga, pictures)
}

type Kept = Mutex<Vec<(Config, Amiga, u32)>>;

fn test(rom: &[u8], kept: &Kept, script: &Path, out: Option<&Path>) -> Result {
    let text = fs::read_to_string(script).unwrap_or_default();
    let (mut config, mut amiga, mut done) = (Config::default(), None, 0);
    let mut found = Result::Skipped("no picture");
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words[..] {
            ["regression", "setup", kind, ..] => {
                let (ecs_agnus, ecs_denise) = match kind {
                    "A500_OCS_1MB" => (false, false),
                    "A500_ECS_1MB" => (true, false),
                    "A500_PLUS_1MB" => (true, true),
                    _ => return Result::Skipped("another machine"),
                };
                config = Config { ecs_agnus, ecs_denise, ..config };
            }
            ["cpu", "set", "revision", ..] => return Result::Skipped("another processor"),
            ["amiga", "set", "VIDEO_FORMAT", "NTSC"] => return Result::Skipped("NTSC"),
            ["screenshot", "set", ..] => return Result::Skipped("another cutout"),
            ["regression", "run", _] => {
                let Some(disk) = disk_of(script) else { return Result::Skipped("no disk") };
                let (started, pictures) = started(rom, config, disk.into(), kept);
                (amiga, done) = (Some(started), pictures);
            }
            ["wait", n, ..] => {
                let Some(amiga) = &mut amiga else { continue };
                (core::mem::take(&mut done)..n.parse::<u32>().unwrap_or(9) * 50).for_each(|_| amiga.run_picture());
            }
            ["screenshot", "save", _] => {
                let Some(amiga) = &mut amiga else { continue };
                let Ok(wanted) = fs::read(script.with_extension("raw")) else { return Result::Skipped("no picture of theirs") };
                if wanted.len() != W * HEIGHT * 3 {
                    return Result::Skipped("another size");
                }
                let pictures = [1, 2, 3].map(|sharp| {
                    amiga.board.shown.sharp = sharp;
                    let mut pixels = vec![0u32; WIDTH * HEIGHT];
                    pixels.chunks_mut(WIDTH * HEIGHT / PARTS).enumerate().for_each(|(i, p)| amiga.board.shown.draw(i, p));
                    let ours: Vec<u8> = pixels.chunks(WIDTH).flat_map(|r| &r[LEFT..LEFT + W]).flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
                    (CURVES.iter().map(|c| differences(&ours, &wanted, c)).min().unwrap(), ours)
                });
                let ((count, lines, first), ours) = pictures.into_iter().min().unwrap();
                if let Some(out) = out.filter(|_| count > 0) {
                    let mut ppm = format!("P6 {} {HEIGHT} 255\n", 2 * W).into_bytes();
                    for (a, b) in ours.chunks(W * 3).zip(wanted.chunks(W * 3)) {
                        ppm.extend(a);
                        ppm.extend(b);
                    }
                    fs::write(out.join(script.file_stem().unwrap()).with_extension("ppm"), ppm).unwrap();
                }
                found = Result::Compared(count, lines, first);
            }
            _ => {}
        }
    }
    found
}

/// The pictures were made by two versions with different curves of brightness, here by the sixteen steps of a colour.
const CURVES: [[u8; 16]; 2] = [
    [0, 16, 32, 48, 64, 80, 96, 112, 128, 144, 160, 176, 192, 208, 224, 240],
    [0, 0, 0, 28, 43, 56, 72, 89, 106, 123, 141, 159, 178, 197, 216, 236],
];

/// Pixels that differ, lines with such pixels, the first line.
fn differences(ours: &[u8], theirs: &[u8], curve: &[u8; 16]) -> (usize, usize, usize) {
    let (mut count, mut lines, mut first) = (0, 0, 0);
    // Half as bright is between two steps.
    let seen = |v: u8| {
        let (step, rest) = (v as usize / 17, v as usize % 17);
        let (a, b) = (curve[step] as usize, curve[(step + 1).min(15)] as usize);
        (a + (b - a) * rest / 17) as u8
    };
    let table: [u8; 256] = std::array::from_fn(|v| seen(v as u8));
    for (y, (a, b)) in ours.chunks(W * 3).zip(theirs.chunks(W * 3)).enumerate() {
        let n = a.chunks(3).zip(b.chunks(3)).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| table[*a as usize].abs_diff(*b) > 8)).count();
        if n > 0 {
            if lines == 0 {
                first = y + 26;
            }
            count += n;
            lines += 1;
        }
    }
    (count, lines, first)
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let out = args.iter().position(|a| a == "--out").map(|i| PathBuf::from(&args[i + 1]));
    let [rom, folder, rest @ ..] = &args[..] else { return eprintln!("vamigats KICKSTART FOLDER [PART OF A PATH] [--out DIR]") };
    let part = rest.first().filter(|p| *p != "--out");
    let (rom, folder) = (fs::read(rom).unwrap(), PathBuf::from(folder));
    let mut all = Vec::new();
    scripts(&folder, &mut all);
    all.retain(|p| part.is_none_or(|part| p.to_string_lossy().contains(part.as_str())));
    all.sort();
    let kept = Kept::default();
    let (next, results) = (AtomicUsize::new(0), Mutex::new(BTreeMap::new()));
    let threads = thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(2).max(1));
    thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some(script) = all.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let result = std::panic::catch_unwind(|| test(&rom, &kept, script, out.as_deref())).unwrap_or(Result::Skipped("PANIC"));
                    results.lock().unwrap().insert(script.clone(), result);
                }
            });
        }
    });
    let (mut skipped, mut groups) = (BTreeMap::<&str, usize>::new(), BTreeMap::<String, [usize; 2]>::new());
    for (path, result) in results.into_inner().unwrap() {
        let name = path.strip_prefix(&folder).unwrap();
        match result {
            Result::Skipped(why) => {
                *skipped.entry(why).or_default() += 1;
                if why == "PANIC" {
                    println!("PANIC {}", name.display());
                }
            }
            Result::Compared(count, lines, first) => {
                let group: Vec<_> = name.iter().take(3).map(|p| p.to_string_lossy()).collect();
                let g = groups.entry(group[..group.len().min(3)].join("/")).or_default();
                g[1] += 1;
                g[0] += (count == 0) as usize;
                println!("{} {count} {lines} {first} {}", if count == 0 { "same" } else { "diff" }, name.display());
            }
        }
    }
    let total = groups.values().fold([0; 2], |t, g| [t[0] + g[0], t[1] + g[1]]);
    groups.iter().for_each(|(name, g)| println!("group {}/{} {name}", g[0], g[1]));
    println!("total {}/{}, skipped {skipped:?}", total[0], total[1]);
}
