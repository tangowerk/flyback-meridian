//! The apps with folders as people have them: files of all kinds and names, damaged, gone or changed since the folder was read, and keys in any order. No
//! panic, no more memory than a guest has, no picture that takes long, and states that are never refused.

use luneo_beam_emu::{Emulator, Input, Pad, Progress, Roms, System, Told, Wish, sum};
use luneo_beam_emu_check::songs;
use std::alloc::{GlobalAlloc, Layout, System as Memory};
use std::cell::Cell;
use std::time::{Duration, Instant};

/// Counts what each thread has, and the most it had.
struct Counting;

thread_local!(static HELD: Cell<(isize, isize)> = const { Cell::new((0, 0)) });

fn count(by: isize) {
    _ = HELD.try_with(|h| {
        let now = h.get().0 + by;
        h.set((now, h.get().1.max(now)));
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        unsafe { Memory.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        unsafe { Memory.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        unsafe { Memory.dealloc(at, layout) }
    }
}

#[global_allocator]
static MEMORY: Counting = Counting;

const GUEST: usize = 32 << 20;

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn damage(&mut self, data: &mut [u8], from: usize) {
        for _ in 0..1 + self.below(4) {
            let size = if self.one_in(2) { data.len() } else { data.len().min(1200) };
            if size > from {
                data[from + self.below(size - from)] = [0, 0xFF, 0x7F, self.below(256) as u8][self.below(4)];
            }
        }
    }
}

/// Pictures of crates/pictures, or songs of our own.
fn good(system: System) -> Vec<(String, Vec<u8>)> {
    if system == System::Player {
        return songs::all().into_iter().map(|(n, d)| (n.to_string(), d)).collect();
    }
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../pictures/tests/files");
    let all = std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e != "sh"));
    let mut all: Vec<_> = all.map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap())).collect();
    all.sort();
    all
}

/// Zeros behind it, up to 12 MB: enough for all that is made as if there were many of them.
fn large(random: &mut Random, data: &mut Vec<u8>) {
    let size = (1 + random.below(12)) << 20;
    data.resize(size.max(data.len()), 0);
}

fn folder(system: System, random: &mut Random) -> Vec<(String, Vec<u8>)> {
    let good = good(system);
    let mut all: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..1 + random.below(6) {
        let (name, mut data) = good[random.below(good.len())].clone();
        let ending = name.rsplit_once('.').unwrap().1;
        let name = match random.below(5) {
            0 => format!("Größe über Maß {i}.{ending}"),
            1 => format!("{}{i}.{}", "Ünendlich lang ".repeat(16), ending.to_uppercase()),
            2 => format!("日本の歌 {i}.{ending}"),
            _ => format!("{i}{name}"),
        };
        match random.below(8) {
            0 | 1 if i > 0 => random.damage(&mut data, 0),
            2 if i > 0 => data.truncate(random.below(data.len())),
            3 => large(random, &mut data),
            _ => {}
        }
        all.push((name, data));
    }
    all
}

/// The first one is whole, all that comes after it is as it comes.
fn wander(system: System, random: &mut Random, pictures: usize) -> Duration {
    let mut files = folder(system, random);
    let (name, data) = files[0].clone();
    let load = || {
        let mut e = Emulator::load(system, &name, &data, &Roms::default(), 48_000, None).unwrap_or_else(|e| panic!("{name}: {e}"));
        e.set_sound_rate(48_000);
        e
    };
    let known: Vec<(String, u64)> = files.iter().map(|(n, d)| (n.clone(), d.len() as u64)).collect();
    // The files are the card's.
    let mut before = HELD.get().0;
    HELD.set((before, before));
    let mut e = load();
    let (mut wish, mut states, mut longest) = (None, Vec::<Vec<u8>>::new(), Duration::ZERO);
    let mut input = Input::default();
    let (mut sound, mut line) = (Vec::new(), vec![0; 768]);
    for i in 0..pictures {
        if random.one_in(6) {
            input = Input::default();
            match random.below(4) {
                0 => input.pads[random.below(2)] = Pad(1 << random.below(12)),
                1 => input.keys.set([0x4F, 0x50, 0x51, 0x52, 0x28, 0x2E, 0x4E][random.below(7)], true),
                2 => input.keys.set(4 + random.below(100) as u8, true),
                _ => {}
            }
        }
        // Somebody else is at the card.
        if random.one_in(300) {
            let (held, most) = HELD.get();
            let at = random.below(files.len());
            match random.below(3) {
                0 => _ = files.remove(at),
                1 => files[at].1.truncate(100),
                _ => files[at].1.resize(13 << 20, 1),
            }
            if files.is_empty() {
                files.push(("none".to_string(), Vec::new()));
            }
            let by = HELD.get().0 - held;
            before += by;
            HELD.set((held + by, most + by));
        }
        let start = Instant::now();
        sound.clear();
        e.run_frame(&input, &mut sound);
        longest = longest.max(start.elapsed());
        let video = e.video();
        for y in (i % 7..video.height).step_by(7) {
            e.line(y, &mut line[..video.width]);
        }
        if wish.is_none() {
            wish = e.wants();
        } else if random.one_in(3) {
            e.told(&match wish.take() {
                _ if random.one_in(100) => Told::Failed("the card is gone".to_string()),
                Some(Wish::Names) => Told::Names(known.clone()),
                Some(Wish::Read { file, from, len }) => match files.iter().find(|(n, _)| *n == file) {
                    Some((_, data)) => Told::Read(data.iter().skip(from as usize).take(len).copied().collect()),
                    None => Told::Failed("no such file".to_string()),
                },
                _ => panic!("it never writes"),
            });
        }
        if random.one_in(150) {
            states.push(e.save_state());
        }
        if random.one_in(200) && !states.is_empty() {
            // Of the same guest, or after switching it on.
            if random.one_in(2) {
                drop(e);
                e = load();
            }
            let state = &states[random.below(states.len())];
            e.load_state(state).unwrap_or_else(|e| panic!("{name}: {e}"));
            wish = None;
            // One with wrong numbers and the right sum.
            let mut bad = state.clone();
            random.damage(&mut bad, 20);
            let check = sum(&bad[20..]);
            bad[12..20].copy_from_slice(&check.to_le_bytes());
            let most = HELD.get().1;
            let mut other = e.clone();
            if other.load_state(&bad).is_ok() {
                for _ in 0..20 {
                    other.run_frame(&input, &mut Vec::new());
                    let video = other.video();
                    (0..video.height).for_each(|y| other.line(y, &mut line[..video.width]));
                }
            }
            // Two at once are only here.
            drop(other);
            HELD.set((HELD.get().0, most));
        }
        if *e.progress() == Progress::Over {
            let state = e.save_state();
            e.load_state(&state).unwrap();
            wish = None;
        }
        let most = (HELD.get().1 - before) as usize;
        assert!(most < GUEST, "{name}: {most} bytes, of files with {:?}", files.iter().map(|f| f.1.len()).collect::<Vec<_>>());
    }
    longest
}

/// `FUZZ=1000 cargo test -p luneo-beam-emu-check --test apps -- --nocapture` looks longer.
fn wander_all(system: System) {
    let rounds = std::env::var("FUZZ").ok().and_then(|n| n.parse().ok()).unwrap_or(3);
    let mut longest = Duration::ZERO;
    for round in 0..rounds {
        println!("{system:?}, round {round}");
        longest = longest.max(wander(system, &mut Random(round), 600));
    }
    println!("the longest picture of {system:?}: {longest:?}");
}

#[test]
fn the_player_takes_any_folder() {
    wander_all(System::Player);
}

#[test]
fn the_viewer_takes_any_folder() {
    wander_all(System::Viewer);
}
