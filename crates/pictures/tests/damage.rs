//! Cut, damaged and made-up files: an error or an odd picture, never a panic, no more memory than there is, and no step that takes long.

use luneo_beam_pictures::{Decoder, Fault, Goal, Picture, look};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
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
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static MEMORY: Counting = Counting;

/// Besides the room: lines, tables, and half of a small picture once more when it shrinks.
const MORE: usize = 5 << 20;

/// The longest step comes with it.
fn read(data: &[u8], goal: Goal, room: usize) -> (Result<Picture, Fault>, Duration) {
    let data = Arc::new(data.to_vec());
    let before = HELD.get().0;
    HELD.set((before, before));
    let mut longest = Duration::ZERO;
    _ = look(&data);
    let made = Decoder::new(data, goal, room).and_then(|mut decoder| {
        for i in 0.. {
            assert!(i < 200_000, "it doesn't end");
            let start = Instant::now();
            let done = decoder.step();
            longest = longest.max(start.elapsed());
            if done {
                break;
            }
        }
        decoder.finish()
    });
    let most = (HELD.get().1 - before) as usize;
    assert!(most <= room + MORE, "{most} bytes with room for {room}");
    if let Ok(p) = &made {
        assert!(p.width * p.height == p.pixels.len() && p.width > 0 && p.height > 0);
    }
    (made, longest)
}

fn files() -> Vec<(String, Vec<u8>)> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/files");
    let all = std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e != "sh"));
    let mut all: Vec<_> = all.map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap())).collect();
    all.sort();
    all
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }
}

#[test]
fn cut_files() {
    for (name, data) in files() {
        for len in (0..data.len()).step_by(if data.len() > 5000 { 37 } else { 7 }) {
            let (made, _) = read(&data[..len], Goal::Fine, 1 << 20);
            assert!(made.is_err() || len > 40, "{name}, {len} bytes");
        }
    }
}

/// `FUZZ=1000000 cargo test -p luneo-beam-pictures --test damage damaged -- --nocapture` looks longer.
#[test]
fn damaged_files() {
    let rounds = std::env::var("FUZZ").ok().and_then(|n| n.parse().ok()).unwrap_or(4000);
    let files = files();
    let mut random = Random(rounds as u64);
    let mut worst = (Duration::ZERO, String::new());
    for i in 0..rounds {
        let (name, good) = &files[i % files.len()];
        let mut bad = good.clone();
        for _ in 0..1 + random.below(6) {
            // Most of what matters is at the beginning.
            let at = if random.below(3) > 0 { random.below(bad.len().min(700)) } else { random.below(bad.len()) };
            match random.below(6) {
                0 => bad[at] = 0xFF,
                1 => bad[at] = 0,
                2 => bad[at] ^= 1 << random.below(8),
                3 => _ = bad.splice(at..at, [random.below(256) as u8]),
                4 if bad.len() > 100 => _ = bad.drain(at..(at + 1 + random.below(20)).min(bad.len())),
                _ => bad[at] = random.below(256) as u8,
            }
        }
        let goal = if random.below(2) == 0 { Goal::Fine } else { Goal::Screen };
        let room = [200_000, 6 << 20, 24 << 20][random.below(3)];
        let (_, time) = read(&bad, goal, room);
        if time > worst.0 {
            worst = (time, name.clone());
        }
    }
    println!("the longest step: {worst:?}");
}

/// Sizes and pieces as only somebody with bad intentions writes them, 1 MB of each.
#[test]
fn made_up_files() {
    const MANY: usize = 1 << 20;
    let chunk = |name: &[u8], data: &[u8]| [&(data.len() as u32).to_be_bytes(), name, data, &[0; 4]].concat();
    let png = |w: u32, h: u32, bits: u8, kind: u8, rest: &[Vec<u8>]| {
        let head = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[bits, kind, 0, 0, 0]].concat();
        [&b"\x89PNG\r\n\x1a\n"[..], &chunk(b"IHDR", &head), &rest.concat()].concat()
    };
    let zlib = |blocks: &[u8]| [&[0x78, 0x01][..], blocks].concat();
    let fill = |some: &[u8]| some.iter().copied().cycle().take(MANY).collect::<Vec<u8>>();
    let iff = |w: u16, h: u16, planes: u8, packed: u8, colours: usize, body: &[u8]| {
        let head = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[0; 4], &[planes, 0, packed], &[0; 9]].concat();
        let part = |name: &[u8], data: &[u8]| [name, &(data.len() as u32).to_be_bytes(), data].concat();
        [&b"FORM\0\0\0\0ILBM"[..], &part(b"BMHD", &head), &part(b"CMAP", &vec![7; colours]), &part(b"BODY", body)].concat()
    };
    let gif = |w: u16, h: u16, codes: &[u8]| {
        let codes: Vec<u8> = codes.chunks(255).flat_map(|c| [&[c.len() as u8], c].concat()).collect();
        [&b"GIF89a\x01\0\x01\0\x80\0\0\x01\x02\x03\x04\x05\x06,\0\0\0\0"[..], &w.to_le_bytes(), &h.to_le_bytes(), &[0, 7], &codes].concat()
    };
    // Every colour with its own blocks, up to 4x4 of them.
    let jpeg = |w: u16, h: u16, kind: u8, parts: &[u8], data: &[u8]| {
        let n = parts.len() as u8;
        let head = [&[0xFF, 0xD8, 0xFF, kind, 0, 8 + 3 * n, 8][..], &h.to_be_bytes(), &w.to_be_bytes(), &[n]].concat();
        let list: Vec<u8> = (0..n).flat_map(|i| [i, parts[i as usize], 0]).collect();
        // One code for each of two symbols: 0, and a number of one bit.
        let codes: Vec<u8> = [0, 0x10].iter().flat_map(|t| [&[*t, 0, 2][..], &[0; 14], &[0, 1]].concat()).collect();
        let scan: Vec<u8> = (0..n).flat_map(|i| [i, 0]).collect();
        let to = if kind == 0xC2 { 0 } else { 63 };
        [&head[..], &list, &[0xFF, 0xC4, 0, 2 + codes.len() as u8], &codes, &[0xFF, 0xDA, 0, 6 + 2 * n, n], &scan, &[0, to, 0], data].concat()
    };
    let bmp = |w: i32, h: i32, bits: u16, data: &[u8]| {
        [&b"BM\0\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0"[..], &w.to_le_bytes(), &h.to_le_bytes(), &[1, 0], &bits.to_le_bytes(), &[0; 24], data].concat()
    };
    let large = zlib(&fill(&[0, 0xFF, 0xFF, 0, 0]));
    let files = [
        ("no bytes in stored blocks", png(100, 100, 8, 2, &[chunk(b"IDAT", &zlib(&fill(&[0, 0, 0, 0xFF, 0xFF])))])),
        ("no bytes in fixed blocks", png(100, 100, 8, 2, &[chunk(b"IDAT", &zlib(&fill(&[0x02, 0x08, 0x20, 0x80, 0x00])))])),
        ("pieces without data", png(100, 100, 8, 2, &[fill(&chunk(b"IDAT", &[]))])),
        ("palettes", png(100, 100, 8, 3, &[chunk(b"PLTE", &vec![1; MANY]), chunk(b"tRNS", &vec![1; MANY]), chunk(b"PLTE", &vec![1; MANY]), chunk(b"IDAT", &[])])),
        ("the widest", png(65_535, 7000, 16, 6, &[chunk(b"IDAT", &large)])),
        ("the highest", png(1, 65_535, 16, 6, &[chunk(b"IDAT", &large)])),
        ("too large", png(u32::MAX, u32::MAX, 16, 6, &[chunk(b"IDAT", &large)])),
        ("clear, clear, clear", gif(100, 100, &fill(&[0x80, 0x00, 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40]))),
        ("a wide GIF", gif(65_535, 7000, &fill(&[0x80, 0x05]))),
        ("many planes", iff(65_535, 1000, 24, 1, 0, &fill(&[0x81, 0x55]))),
        ("nothing packed", iff(320, 200, 8, 1, 12, &fill(&[0x80]))),
        ("colours", iff(320, 200, 6, 0, MANY, &fill(&[1, 2, 3]))),
        ("four large parts", jpeg(65_535, 100, 0xC0, &[0x44; 4], &fill(&[0]))),
        ("three uneven parts", jpeg(65_535, 3000, 0xC0, &[0x41, 0x14, 0x33], &fill(&[0x24]))),
        ("large and in scans", jpeg(65_535, 7000, 0xC2, &[0x44, 0x11, 0x11], &fill(&[0x24]))),
        ("a wide BMP", bmp(65_535, 7000, 32, &fill(&[1, 2, 3]))),
        ("the other way", bmp(65_535, -7000, 1, &fill(&[1, 2, 3]))),
        ("no way", bmp(-1, i32::MIN, 24, &fill(&[1, 2, 3]))),
    ];
    for (name, data) in files {
        for goal in [Goal::Fine, Goal::Screen] {
            for room in [6 << 20, 22 << 20] {
                let start = Instant::now();
                let (made, mut longest) = read(&data, goal, room);
                // A busy computer may stop the test in the middle of a step, but a step that is slow by itself is slow each time.
                for _ in 0..3 {
                    if longest >= Duration::from_secs(1) {
                        longest = longest.min(read(&data, goal, room).1);
                    }
                }
                assert!(longest < Duration::from_secs(1), "{name}: a step of {longest:?}");
                assert!(name != "a wide BMP" || made.as_ref().is_ok_and(|p| p.damaged));
                println!("{name}, {goal:?}, {} MB: {:?}, a step {longest:?}, all {:?}", room >> 20, made.map(|p| (p.width, p.height, p.damaged)), start.elapsed());
            }
        }
    }
}
