//! What the TV set shows of a picture, as a PNG of 4:3: `cargo run --release -p luneo-beam-emu --example viewer FILE OUT.png [KEYS]`
//!
//! KEYS are pressed one after the other: `l r u d` arrows, `o` OK, `b` back, `f` fit, `m` mode, `i` name and size, `+` `-`; `.` waits half a second, a capital
//! arrow is held for as long. The other pictures of the folder are there, too. With OUT ending in `%` every picture of the screen gets a file of its own.

use std::alloc::{GlobalAlloc, Layout, System as System_};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use luneo_beam_emu::{Emulator, Input, Progress, Roms, System, Told, Wish};

/// Counts what the viewer has at most: on the Pi there are 32 MB.
struct Counted;
static NOW: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

// SAFETY: the system's own, only counted.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        MOST.fetch_max(NOW.fetch_add(layout.size(), Relaxed) + layout.size(), Relaxed);
        unsafe { System_.alloc(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        NOW.fetch_sub(layout.size(), Relaxed);
        unsafe { System_.dealloc(block, layout) }
    }
}

#[global_allocator]
static COUNTED: Counted = Counted;

struct Tv {
    viewer: Emulator,
    folder: std::path::PathBuf,
    out: String,
    pictures: usize,
    there: usize,
    took: Vec<Duration>,
    most: usize,
    told: Option<Told>,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, out, keys @ ..] = &args[..] else { panic!("FILE OUT.png [KEYS]") };
    let mut tv = play(file, out, keys);
    // Other programs only make it slower: the shortest time of some counts.
    for _ in 1..std::env::var("TIMES").map_or(1, |n| n.parse().expect("a number")) {
        tv.took.iter_mut().zip(play(file, out, keys).took).for_each(|(best, took)| *best = took.min(*best));
    }
    let video = tv.viewer.video();
    println!("{:?} {}x{}, there after {}, {} pictures, {:?} each", tv.viewer.screen(), video.width, video.height, tv.there, tv.pictures, tv.took.iter().sum::<Duration>() / tv.pictures as u32);
    let mut longest: Vec<_> = tv.took.iter().enumerate().collect();
    longest.sort_by_key(|(_, took)| std::cmp::Reverse(**took));
    println!("at most {:.1} MB", tv.most as f64 / 1048576.0);
    println!("longest: {}", longest.iter().take(8).map(|(i, took)| format!("{took:.1?} at {i}")).collect::<Vec<_>>().join(", "));
    if !out.ends_with('%') {
        write(&tv.viewer, out);
    }
}

fn play(file: &str, out: &str, keys: &[String]) -> Tv {
    let path = Path::new(file);
    let name = path.file_name().expect("a file").to_string_lossy();
    let data = std::fs::read(path).expect(file);
    let viewer = Emulator::load(System::Viewer, &name, &data, &Roms::default(), 48_000, None).unwrap_or_else(|e| panic!("{file}: {e}"));
    let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf();
    drop(data);
    let mut tv = Tv { viewer, folder, out: out.into(), pictures: 0, there: 0, took: Vec::new(), most: 0, told: None };
    while *tv.viewer.progress() == Progress::Starting {
        tv.run(&Input::default());
    }
    let there = tv.pictures;
    tv.wait(20);
    for key in keys.iter().flat_map(|k| k.chars()) {
        let usage = match key.to_ascii_lowercase() {
            'l' => 0x50,
            'r' => 0x4F,
            'u' => 0x52,
            'd' => 0x51,
            'o' => 0x28,
            'b' => 0x2A,
            'f' => 0x09,
            'm' => 0x10,
            'i' => 0x0C,
            '+' => 0x57,
            '-' => 0x56,
            _ => 0,
        };
        let mut input = Input::default();
        input.keys.set(usage, usage > 0);
        (0..if key == '.' || key.is_ascii_uppercase() { 25 } else { 2 }).for_each(|_| tv.run(&input));
        tv.wait(8);
    }
    tv.there = there;
    tv
}

impl Tv {
    fn wait(&mut self, pictures: usize) {
        (0..pictures).for_each(|_| self.run(&Input::default()));
    }

    /// As the kernel does it.
    fn run(&mut self, input: &Input) {
        MOST.store(NOW.load(Relaxed), Relaxed);
        let begin = Instant::now();
        if let Some(told) = self.told.take() {
            self.viewer.told(&told);
        }
        self.viewer.run_frame(input, &mut Vec::new());
        let video = self.viewer.video();
        let mut line = vec![0; video.width];
        for y in 0..video.height {
            self.viewer.line(y, &mut line);
            std::hint::black_box(&line);
        }
        self.took.push(begin.elapsed());
        self.most = self.most.max(MOST.load(Relaxed));
        if let Some(name) = self.out.strip_suffix('%') {
            write(&self.viewer, &format!("{name}{:04}.png", self.pictures));
        }
        self.pictures += 1;
        self.told = self.viewer.wants().map(|wish| self.answer(wish));
    }

    fn answer(&self, wish: Wish) -> Told {
        match wish {
            Wish::Names => {
                let files = std::fs::read_dir(&self.folder).into_iter().flatten().flatten();
                let mut files: Vec<_> = files.map(|f| (f.file_name().to_string_lossy().into_owned(), f.metadata().map_or(0, |m| m.len()))).filter(|f| System::Viewer.can_load(&f.0)).collect();
                files.sort_by_key(|f| f.0.to_lowercase());
                Told::Names(files)
            }
            Wish::Read { file, from, len } => {
                let mut data = Vec::with_capacity(len);
                let read = std::fs::File::open(self.folder.join(file)).and_then(|mut f| {
                    f.seek(SeekFrom::Start(from))?;
                    f.take(len as u64).read_to_end(&mut data)
                });
                read.map_or_else(|e| Told::Failed(e.to_string()), |_| Told::Read(data))
            }
            Wish::Write { .. } | Wish::Journal => Told::Failed("only read".into()),
        }
    }
}

/// Each line becomes as many as a picture of 1440x1152 has for it, so that all modes look as on the tube.
fn write(viewer: &Emulator, out: &str) {
    const SIZE: (usize, usize) = (1536, 1152);
    let video = viewer.video();
    let mut raw = Vec::new();
    let mut line = vec![0; video.width];
    for y in 0..SIZE.1 {
        viewer.line(y * video.height / SIZE.1, &mut line);
        raw.push(0);
        raw.extend((0..SIZE.0).flat_map(|x| {
            let [_, rgb @ ..] = line[x * video.width / SIZE.0].to_be_bytes();
            rgb
        }));
    }
    // Not packed: blocks of 64 KB as they are.
    let mut packed = vec![0x78, 1];
    let mut blocks = raw.chunks(0xFFFF).peekable();
    while let Some(block) = blocks.next() {
        packed.push(blocks.peek().is_none() as u8);
        packed.extend((block.len() as u16).to_le_bytes());
        packed.extend((!(block.len() as u16)).to_le_bytes());
        packed.extend(block);
    }
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), v| ((a + *v as u32) % 65_521, (b + a + *v as u32) % 65_521));
    packed.extend((b << 16 | a).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut head = Vec::new();
    [SIZE.0 as u32, SIZE.1 as u32].iter().for_each(|n| head.extend(n.to_be_bytes()));
    head.extend([8, 2, 0, 0, 0]);
    for (name, data) in [(b"IHDR", &head[..]), (b"IDAT", &packed), (b"IEND", &[])] {
        let part = [&name[..], data].concat();
        let crc = !part.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }));
        png.extend((data.len() as u32).to_be_bytes());
        png.extend(part);
        png.extend(crc.to_be_bytes());
    }
    std::fs::write(out, png).expect(out);
}
