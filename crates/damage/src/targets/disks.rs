//! What is on a stick: its tables, FAT and exFAT, and a stick that answers whatever it likes.

use super::{Input, MB};
use crate::Target;
use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx};
use flyback_files::{Answer as Ask, Device, Error as Trouble, Files, Found, exfat};
use flyback_platter::{Medium, change::{Form, New}};
use flyback_storage::{Answer, Broken, Data, Disk, Drive, Error, Job, Look, Outcome, Part, STATUS, Stage, What, Why};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, LazyLock};
use std::task::Poll;

pub const ALL: &[Target] = &[
    Target { name: "stick", seeds: talks, run: talk, longest: 4096, memory: 4 * MB, cases: 3000 },
    Target { name: "tables", seeds: || seeds(&TABLES), run: |d| whole(&TABLES, d), longest: LONGEST, memory: 16 * MB, cases: 300 },
    Target { name: "fat16", seeds: || seeds(&FAT16), run: |d| files(&FAT16, d), longest: LONGEST, memory: 16 * MB, cases: 600 },
    Target { name: "fat32", seeds: || seeds(&FAT32), run: |d| files(&FAT32, d), longest: LONGEST, memory: 16 * MB, cases: 600 },
    Target { name: "exfat", seeds: || seeds(&EXFAT), run: |d| files(&EXFAT, d), longest: LONGEST, memory: 16 * MB, cases: 600 },
    Target { name: "library", seeds: || seeds(&FAT32), run: library, longest: LONGEST, memory: 16 * MB, cases: 300 },
    Target { name: "part-tables", seeds: || seeds(&TABLES), run: |d| part(&TABLES, d), longest: LONGEST, memory: 32 * MB, cases: 300 },
    Target { name: "part-fat16", seeds: || seeds(&FAT16), run: |d| part(&FAT16, d), longest: LONGEST, memory: 32 * MB, cases: 300 },
    Target { name: "part-fat32", seeds: || seeds(&FAT32), run: |d| part(&FAT32, d), longest: LONGEST, memory: 32 * MB, cases: 200 },
    Target { name: "part-exfat", seeds: || seeds(&EXFAT), run: |d| part(&EXFAT, d), longest: LONGEST, memory: 32 * MB, cases: 300 },
    Target { name: "part-cut", seeds: || seeds(&CUT), run: |d| part(&CUT, d), longest: LONGEST, memory: 32 * MB, cases: 200 },
    Target { name: "part-amiga", seeds: || seeds(&RIGID), run: |d| remade(&RIGID, d), longest: LONGEST, memory: 32 * MB, cases: 1000 },
    Target { name: "part-volume", seeds: || seeds(&AMIGA), run: |d| remade(&AMIGA, d), longest: LONGEST, memory: 32 * MB, cases: 1000 },
    Target { name: "part-dos", seeds: || seeds(&DOS), run: |d| remade(&DOS, d), longest: LONGEST, memory: 32 * MB, cases: 600 },
    Target { name: "grow", seeds: || seeds(&CARD), run: grow, longest: LONGEST, memory: 64 * MB, cases: 40 },
];

const LONGEST: usize = MOST * 512 + 8;
/// So many blocks of an image are part of the input.
const MOST: usize = 160;

/// An image, and which of its blocks have something in them that matters.
struct Base {
    data: Arc<Vec<u8>>,
    blocks: Vec<u32>,
}

fn run(command: &mut Command) {
    let out = command.env("LC_ALL", "C.UTF-8").env("MTOOLS_SKIP_CHECK", "1").output().unwrap_or_else(|e| panic!("{command:?}: {e}"));
    assert!(out.status.success(), "{command:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A volume with folders in folders, long names, a file in pieces. `size` in blocks.
fn volume(program: &[&str], size: u64) -> Vec<u8> {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!("damage-{}-{}", std::process::id(), MADE.fetch_add(1, Relaxed)));
    std::fs::File::create(&path).unwrap().set_len(size * 512).unwrap();
    run(Command::new(program[0]).args(&program[1..]).arg(&path));
    let image = Memory { base: Arc::new(std::fs::read(&path).unwrap()), changed: Rc::default() };
    std::fs::remove_file(&path).unwrap();
    let mut files = Files::new(image.clone());
    let text: Vec<u8> = (0..9000u32).map(|i| (i % 251) as u8 + 1).collect();
    for folder in ["/games", "/games/A long name of a folder", "/games/A long name of a folder/deep", "/keep"] {
        wait(|| files.make_folder(folder)).unwrap();
    }
    for i in 0..3 {
        // In turns, so that both are in pieces.
        for name in ["/games/first of them.d64", "/keep/second.bin"] {
            wait(|| files.write(name, i * 1500, &text[..1500])).unwrap();
        }
    }
    for name in ["/note.txt", "/games/A long name of a folder/deep/ä ö ü ß 漢字.txt", "/games/gone"] {
        wait(|| files.write(name, 0, &text[..700])).unwrap();
    }
    wait(|| files.remove("/games/gone")).unwrap();
    wait(|| files.tidy()).unwrap();
    image.all()
}

fn base(data: Vec<u8>) -> Base {
    // What only has the text above in it says nothing.
    let is_text = |b: &[u8]| b.windows(2).filter(|w| w[1] == w[0].wrapping_add(1)).count() > 400;
    let blocks = data.as_chunks::<512>().0.iter().enumerate().filter(|(_, b)| **b != [0; 512] && !is_text(&b[..])).map(|(i, _)| i as u32).take(MOST).collect();
    Base { data: Arc::new(data), blocks }
}

/// Without the first block, which `Memory` makes up as a card has it.
static FAT16: LazyLock<Base> = LazyLock::new(|| base(volume(&["mkfs.fat", "-F16", "-s1", "-n", "SMALL", "-i", "1234ABCD"], 6000)));
static FAT32: LazyLock<Base> = LazyLock::new(|| base(volume(&["mkfs.fat", "-F32", "-s1", "-n", "LARGE", "-i", "1234ABCD"], 67_000)));
static EXFAT: LazyLock<Base> = LazyLock::new(|| base(volume(&["mkfs.exfat", "-q", "-b", "4K", "-c", "1K", "-L", "Größe", "-i", "0x1234ABCD"], 8000)));
/// A GPT with two partitions, and an old table with a chain.
static TABLES: LazyLock<Base> = LazyLock::new(|| {
    let (fat, ex) = (&FAT16.data, &EXFAT.data);
    let (one, two) = (64, 64 + fat.len() / 512 + 8);
    let mut d = vec![0; (two + ex.len() / 512 + 40) * 512];
    let blocks = d.len() / 512;
    d[one * 512..][..fat.len()].copy_from_slice(&fat[..]);
    d[two * 512..][..ex.len()].copy_from_slice(&ex[..]);
    let entry = |from: usize, len: usize| {
        let mut e = [0; 128];
        e[..32].fill(0x11);
        e[32..40].copy_from_slice(&(from as u64).to_le_bytes());
        e[40..48].copy_from_slice(&((from + len - 1) as u64).to_le_bytes());
        e
    };
    d[1024..1152].copy_from_slice(&entry(one, fat.len() / 512));
    d[1152..1280].copy_from_slice(&entry(two, ex.len() / 512));
    let head = &mut d[512..604];
    head[..8].copy_from_slice(b"EFI PART");
    head[8..12].copy_from_slice(&[0, 0, 1, 0]);
    head[12] = 92;
    head[24] = 1;
    head[32..40].copy_from_slice(&(blocks as u64 - 1).to_le_bytes());
    head[72] = 2;
    head[80] = 8;
    head[84] = 128;
    d[450] = 0xEE;
    d[454] = 1;
    d[458..462].copy_from_slice(&(blocks as u32 - 1).to_le_bytes());
    d[510..512].copy_from_slice(&[0x55, 0xAA]);
    // For whoever takes the 0xEE away: a chain that begins in the gap.
    let mut link = |at: usize, kind: u8, from: usize, len: usize, next: usize| {
        let b = &mut d[at * 512..][..512];
        b[450] = kind;
        b[454..458].copy_from_slice(&(from as u32).to_le_bytes());
        b[458..462].copy_from_slice(&(len as u32).to_le_bytes());
        if next > 0 {
            b[466] = 5;
            b[470..474].copy_from_slice(&(next as u32).to_le_bytes());
            b[474] = 1;
        }
        b[510..].copy_from_slice(&[0x55, 0xAA]);
    };
    link(40, 6, one - 40, fat.len() / 512, 1);
    link(41, 7, two - 41, ex.len() / 512, 0);
    d[466] = 5;
    d[470] = 40;
    d[474] = 9;
    mend_gpt(&mut d);
    base(d)
});

/// For `part`: no block in front of it, and an end to what it may read.
struct Whole(Memory, u64);

impl flyback_platter::Medium for Whole {
    fn blocks(&self) -> u64 {
        self.0.base.len() as u64 / 512 + self.1
    }

    async fn read(&self, at: u64, count: u32) -> Result<Vec<u8>, String> {
        assert!((1..=flyback_platter::MOST).contains(&count) && at + count as u64 <= self.blocks());
        BLOCKS.set(BLOCKS.get() + count as usize);
        assert!(BLOCKS.get() < 4_000_000, "it reads without an end");
        Ok((at..at + count as u64).flat_map(|i| self.0.changed.borrow().get(&i).copied().or_else(|| self.0.get(i)).unwrap_or([0; 512])).collect())
    }

    async fn write(&self, at: u64, data: Vec<u8>) -> Result<(), String> {
        for (b, i) in data.as_chunks::<512>().0.iter().zip(at..) {
            assert!(i < self.blocks());
            self.0.changed.borrow_mut().insert(i, *b);
        }
        Ok(())
    }

    async fn store(&self) -> Result<(), String> {
        Ok(())
    }
}

fn at_once<T>(work: impl Future<Output = T>) -> T {
    match std::pin::pin!(work).poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
        Poll::Ready(done) => done,
        Poll::Pending => panic!("nothing waits here"),
    }
}

/// A disk with the FAT32 in a partition, of which a change was cut off in the moment that decides.
static CUT: LazyLock<Base> = LazyLock::new(|| {
    let mut d = vec![0; 8192 * 512];
    d.extend_from_slice(&FAT32.data);
    let len = (d.len() / 512 - 8192) as u32;
    d.resize(100_000 * 512, 0);
    d[450] = 0x0C;
    d[454..458].copy_from_slice(&8192u32.to_le_bytes());
    d[458..462].copy_from_slice(&len.to_le_bytes());
    d[510..512].copy_from_slice(&[0x55, 0xAA]);
    let m = Whole(Memory { base: Arc::new(d), changed: Rc::default() }, 0);
    at_once(flyback_platter::resize::resize(&m, 1, 90_112, &mut |_, _| ())).unwrap();
    // The journal is still there. Its entry leads to it again.
    let (_, b) = m.0.changed.borrow().iter().find(|(_, b)| b.starts_with(b"FLYBACK PART 1")).map(|(at, b)| (*at, *b)).map(|(at, _)| (at, at)).unwrap();
    let mut data = m.0.all();
    data[450] = flyback_platter::table::CUT;
    data[454..458].copy_from_slice(&(b as u32).to_le_bytes());
    data[458..462].copy_from_slice(&2000u32.to_le_bytes());
    // That one and the table count, not all the others.
    let data = Arc::new(data);
    Base { data, blocks: [0, b as u32, b as u32 + 1, b as u32 + 2, b as u32 + 3, 8192, 8193].into() }
});

/// As `part` and `mkdisk` make it, and of its blocks the first 48.
fn made(blocks: usize, parts: &[(Form, u64)]) -> Base {
    use flyback_platter::{Table, change};
    let m = Whole(Memory { base: Arc::new(vec![0; blocks * 512]), changed: Rc::default() }, 0);
    let new = |form: Form| New { form, label: "Work".into(), serial: 7, now: 1_798_893_005 };
    at_once(async {
        if let [(form, 0)] = parts {
            return change::whole(&m, &new(*form), &mut |_, _| ()).await;
        }
        Table::blank(&m, parts[0].0.is_amiga(), 7)?.store(&m).await?;
        for (form, len) in parts {
            let table = Table::of(&m).await?;
            let from = table.gaps()[0].0;
            change::add(&m, (from, table.round(from, *len)), &new(*form), &mut |_, _| ()).await?;
        }
        Ok(())
    }).unwrap();
    let mut base = base(m.0.all());
    base.blocks.truncate(48);
    base
}

static RIGID: LazyLock<Base> = LazyLock::new(|| made(12_000, &[(Form::Ofs, 2048), (Form::Ffs, 3200), (Form::Ofs, 2048)]));
static AMIGA: LazyLock<Base> = LazyLock::new(|| made(9000, &[(Form::Ofs, 0)]));
static DOS: LazyLock<Base> = LazyLock::new(|| made(60_000, &[(Form::Fat16, 20_160), (Form::Fat16, 20_160)]));

/// An image that somebody else has made, and everything that changes one.
fn remade(base: &'static Base, data: &[u8]) {
    use flyback_platter::{Table, change, image as images, volume::volume};
    BLOCKS.set(0);
    let m = Whole(image(base, data).0, 0);
    at_once(async {
        _ = images::look(&m, m.blocks()).await;
        let Ok(table) = Table::of(&m).await else { return };
        let amiga = base.data.starts_with(b"RDSK") || base.data.starts_with(b"DOS");
        let new = |form: Form| New { form, label: "New".into(), serial: 9, now: 0 };
        let (one, other) = if amiga { (Form::Ofs, Form::Ffs) } else { (Form::Fat16, Form::Fat32) };
        for p in table.parts.iter().take(4) {
            _ = (table.reach(p), table.with(p.number, None));
            _ = volume(&m, p.from, p.len, true).await;
            _ = change::name(&m, p, "Other").await;
        }
        for form in [one, other, Form::Exfat] {
            let Ok(table) = Table::of(&m).await else { return };
            for (from, len) in table.gaps().into_iter().take(3) {
                let len = table.round(from, len.min(9000));
                if new(form).fits(&table, from, len).is_ok() {
                    _ = change::add(&m, (from, len), &new(form), &mut |_, _| ()).await;
                }
            }
        }
        for number in [2, 1, 3] {
            _ = change::format(&m, number, &new(one), &mut |_, _| ()).await;
            _ = change::remove(&m, number).await;
        }
        if amiga {
            _ = change::whole(&m, &new(other), &mut |_, _| ()).await;
        }
        // However damaged it was: made anew it is right.
        Table::blank(&m, amiga, 7).unwrap().store(&m).await.unwrap();
        let table = Table::of(&m).await.unwrap();
        assert!(table.doubt.is_none() && table.parts.is_empty());
    });
}

/// What `part` does with a disk: looks at all of it, and then changes it.
fn part(base: &'static Base, data: &[u8]) {
    use flyback_platter::{Areas, Table, change, check::check, image as images, resize, tree, volume::volume};
    let (memory, how) = image(base, data);
    if how & 1 != 0 && memory.get(0).is_some_and(|b| b[3..8] == *b"EXFAT") {
        mend_exfat(&mut memory.changed.borrow_mut(), 0);
    }
    BLOCKS.set(0);
    let m = Whole(memory, 30_000);
    at_once(async {
        _ = images::look(&m, m.0.base.len() as u64).await;
        let Ok(table) = Table::of(&m).await else { return };
        _ = table.gaps();
        if let Ok(areas) = Areas::of(&m, &table, None).await {
            let (mut at, mut n) = (0, 0);
            while let (_, len @ 1..) = areas.next(at, 1 << 16) {
                (at, n) = (at + len, n + 1);
                assert!(n < 200_000);
            }
            assert_eq!(at, areas.len);
        }
        for p in table.parts.iter().take(4) {
            _ = (table.reach(p), table.with(p.number, None));
            let Ok(v) = volume(&m, p.from, p.len, true).await else { continue };
            if let Some(shape) = &v.shape {
                _ = check(&m, p.from, shape, |_| ()).await;
                _ = tree::Chains::new(&m, shape, p.from).next(5).await;
                _ = change::name(&m, p, "NEW").await;
                // A volume of its own gets a table in front of it only here.
                _ = resize::resize(&m, p.number, p.len + 8192, &mut |_, _| ()).await;
                _ = resize::resize(&m, p.number, p.len.saturating_sub(8192), &mut |_, _| ()).await;
            }
        }
        _ = resize::finish(&m, &mut |_, _| ()).await;
    });
}

/// The input: a byte that says what is mended, the time, then the blocks.
fn seeds(base: &Base) -> Vec<Vec<u8>> {
    let blocks: Vec<u8> = base.blocks.iter().flat_map(|b| base.data[*b as usize * 512..][..512].iter().copied()).collect();
    [1, 3].map(|how| [&[how, 0][..], &blocks].concat()).to_vec()
}

fn crc(data: impl Iterator<Item = u8>) -> [u8; 4] {
    (!data.fold(!0u32, |crc, b| (0..8).fold(crc ^ b as u32, |crc, _| crc >> 1 ^ 0xEDB8_8320 & (crc & 1).wrapping_neg()))).to_le_bytes()
}

fn mend_gpt(d: &mut [u8]) {
    let long = |d: &[u8], at: usize| u32::from_le_bytes(d[at..at + 4].try_into().unwrap()) as usize;
    let (first, count, size) = (long(d, 512 + 72), long(d, 512 + 80).min(256), long(d, 512 + 12).clamp(92, 512));
    if let Some(entries) = d.get(first * 512..first * 512 + count * 128) {
        let sum = crc(entries.iter().copied());
        d[512 + 88..512 + 92].copy_from_slice(&sum);
    }
    d[512 + 16..512 + 20].fill(0);
    let sum = crc(d[512..512 + size].iter().copied());
    d[512 + 16..512 + 20].copy_from_slice(&sum);
}

/// The sums over the first blocks of an exFAT, and those of the files in its folders.
fn mend_exfat(blocks: &mut HashMap<u64, [u8; 512]>, from: u64) {
    let sum = (0..11).fold(0, |sum, i| exfat::sum(sum, blocks.get(&(from + i)).unwrap_or(&[0; 512]), i as usize));
    let sums: Vec<u8> = sum.to_le_bytes().repeat(128);
    blocks.insert(from + 11, sums.try_into().unwrap());
    for b in blocks.iter_mut().filter(|(at, _)| **at > from + 23).map(|(_, b)| b) {
        for i in 0..16 {
            let n = (b[i * 32 + 1] as usize + 1) * 32;
            if b[i * 32] == 0x85 && i * 32 + n <= 512 {
                let set = &mut b[i * 32..][..n];
                let sum = set.iter().enumerate().filter(|(i, _)| !matches!(i, 2 | 3)).fold(0u16, |s, (_, b)| s.rotate_right(1).wrapping_add(*b as u16));
                set[2..4].copy_from_slice(&sum.to_le_bytes());
            }
        }
    }
}

/// The image with the blocks of the input in it.
fn image(base: &'static Base, data: &[u8]) -> (Memory, u8) {
    let (how, _) = (data.first().copied().unwrap_or(0), 0);
    let mut changed: HashMap<u64, [u8; 512]> = HashMap::new();
    for (at, b) in base.blocks.iter().zip(data.get(2..).unwrap_or_default().chunks(512)) {
        let mut block = [0; 512];
        block[..b.len()].copy_from_slice(b);
        changed.insert(*at as u64, block);
    }
    (Memory { base: base.data.clone(), changed: Rc::new(RefCell::new(changed)) }, how)
}

#[derive(Clone)]
struct Memory {
    base: Arc<Vec<u8>>,
    changed: Rc<RefCell<HashMap<u64, [u8; 512]>>>,
}

impl Memory {
    fn get(&self, at: u64) -> Option<[u8; 512]> {
        let base = self.base.as_chunks::<512>().0.get(usize::try_from(at).ok()?)?;
        Some(*self.changed.borrow().get(&at).unwrap_or(base))
    }

    fn all(&self) -> Vec<u8> {
        (0..self.base.len() as u64 / 512).flat_map(|i| self.get(i).unwrap()).collect()
    }
}

thread_local!(static BLOCKS: Cell<usize> = const { Cell::new(0) });
/// So many are read or written in one step at most.
const STEP: usize = 8;

/// As a card with one partition, from block 1 on, that has it all.
impl BlockDevice for Memory {
    type Error = Error;

    fn read(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), Error> {
        BLOCKS.set(BLOCKS.get() + blocks.len());
        for (block, at) in blocks.iter_mut().zip(start.0..) {
            if at == 0 {
                block.contents = [0; 512];
                block.contents[450] = 0x0C;
                block.contents[454] = 1;
                block.contents[458..462].copy_from_slice(&(self.base.len() as u32 / 512).to_le_bytes());
                block.contents[510..].copy_from_slice(&[0x55, 0xAA]);
            } else {
                block.contents = self.get(at as u64 - 1).ok_or(Error::Read)?;
            }
        }
        Ok(())
    }

    fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), Error> {
        BLOCKS.set(BLOCKS.get() + blocks.len());
        for (block, at) in blocks.iter().zip(start.0..) {
            let at = at.checked_sub(1).filter(|at| (*at as usize) < self.base.len() / 512).ok_or(Error::Write)?;
            self.changed.borrow_mut().insert(at as u64, block.contents);
        }
        Ok(())
    }

    fn num_blocks(&self) -> Result<BlockCount, Error> {
        Ok(BlockCount(self.base.len() as u32 / 512 + 1))
    }
}

impl Device for Memory {}

/// No operation on so small a disk takes more turns: each is a block, and none has to be read often.
const TURNS: usize = 400_000;

fn wait<T, E>(mut ask: impl FnMut() -> Ask<T, E>) -> Result<T, Trouble<E>> {
    for _ in 0..TURNS {
        if let Poll::Ready(done) = ask() {
            return done;
        }
    }
    panic!("it doesn't end");
}

/// Everything that is asked of a disk that was just plugged in, and then some changes.
fn use_it<D: Device<Error = Error> + 'static>(files: &mut Files<D>, mut wait_for: impl FnMut(&mut dyn FnMut() -> bool)) {
    macro_rules! wait {
        ($e:expr) => {{
            let mut answer = None;
            wait_for(&mut || {
                if let Poll::Ready(done) = $e {
                    answer = Some(done);
                }
                answer.is_some()
            });
            answer.unwrap()
        }};
    }
    let mut folders = vec![String::from("/")];
    let mut some = Vec::new();
    let mut buffer = vec![0; 4096];
    for _ in 0..12 {
        let Some(folder) = folders.pop() else { break };
        let list: Vec<Found> = wait!(files.list(&folder)).unwrap_or_default();
        for f in list.into_iter().take(12) {
            let path = format!("{}/{}", folder.trim_end_matches('/'), f.entry.name);
            _ = wait!(files.read(&path, 0, &mut buffer));
            _ = wait!(files.read(&path, 3000, &mut buffer));
            _ = wait!(files.contents(f.cluster, f.entry.size, f.entry.size / 2, &mut buffer));
            _ = wait!(files.find(&path));
            some.push(path.clone());
            folders.push(path);
        }
    }
    _ = wait!(files.room_noted());
    _ = wait!(files.room());
    _ = wait!(files.write("/keep/new.bin", 0, &[1; 3000]));
    _ = wait!(files.write("/keep/new.bin", 3000, &[2; 1000]));
    _ = wait!(files.make_folder("/games/new folder"));
    _ = wait!(files.rename("/keep/new.bin", "/games/new folder/another name.bin"));
    _ = wait!(files.replace("/games/new folder/another name.bin", "/keep/second.bin"));
    _ = wait!(files.patch("/note.txt", 100, &[3; 300]));
    _ = wait!(files.reserve("/keep/reserved", 5000));
    for path in some.iter().take(6) {
        _ = wait!(files.write(path, 0, &[4; 600]));
        _ = wait!(files.remove(path));
    }
    _ = wait!(files.settle());
    _ = wait!(files.tidy());
    _ = wait!(files.list("/"));
}

fn files(base: &'static Base, data: &[u8]) {
    let (memory, how) = image(base, data);
    if how & 1 != 0 && memory.changed.borrow().get(&0).is_some_and(|b| b[3..8] == *b"EXFAT") {
        mend_exfat(&mut memory.changed.borrow_mut(), 0);
    }
    use_it(&mut Files::new(memory), |ask| {
        let begin = std::time::Instant::now();
        for turn in 0.. {
            assert!(turn < TURNS, "it doesn't end");
            let before = BLOCKS.get();
            let ends = ask();
            // Core 0 waits for them.
            assert!(BLOCKS.get() - before <= STEP, "{} blocks in one step", BLOCKS.get() - before);
            if ends {
                if std::env::var_os("LOUD").is_some() {
                    eprintln!("{turn} turns, {:?}", begin.elapsed());
                }
                break;
            }
        }
    });
}

/// The same through all of it: a stick with commands, its partitions, and each volume.
fn whole(base: &'static Base, data: &[u8]) {
    let (memory, how) = image(base, data);
    if how & 2 != 0 {
        memory.changed.borrow_mut().entry(0).and_modify(|b| b[450] = 5);
    }
    if how & 1 != 0 {
        let mut start: Vec<u8> = (0..34).flat_map(|i| memory.get(i).unwrap()).collect();
        mend_gpt(&mut start);
        memory.changed.borrow_mut().insert(1, start[512..1024].try_into().unwrap());
    }
    let mut drive = Drive::new();
    let mut now = 0;
    let mut turn = |drive: &mut Drive| {
        now += 200;
        match drive.poll(now) {
            Some(Job::Restart) => return false,
            Some(job) => drive.answer(serve(&memory, job)),
            None => {}
        }
        true
    };
    let mut disk: Option<Rc<Disk>> = None;
    for _ in 0..20_000 {
        turn(&mut drive);
        disk = drive.take_found();
        if disk.is_some() {
            break;
        }
    }
    let mut look = Look::new(disk.expect("a disk"));
    let volumes = (0..TURNS).find_map(|_| {
        turn(&mut drive);
        if let Poll::Ready(found) = look.poll() { Some(found) } else { None }
    });
    let Ok(volumes) = volumes.expect("it doesn't end") else { return };
    assert!(volumes.len() <= 32);
    for v in volumes.into_iter().take(4) {
        let What::Files(part) = v.what else { continue };
        let mut files: Files<Part> = Files::new(part);
        use_it(&mut files, |ask| {
            let mut ends = false;
            for _ in 0..TURNS {
                ends = ask();
                if ends || !turn(&mut drive) {
                    break;
                }
            }
            assert!(ends, "it doesn't end");
        });
    }
}

/// A stick without any faults.
fn serve(memory: &Memory, job: Job) -> Answer {
    match job {
        Job::Units => Answer::Units(Some(0)),
        Job::Clear(_) | Job::Reset | Job::Restart => Answer::Done(true),
        Job::Status { .. } => Answer::Outcome(Outcome { data: Data::None, got: 0, status: Err(Broken { stage: Stage::Status, why: Why::Timeout }) }),
        Job::Exchange { command, mut data, .. } => {
            let c = &command[15..];
            let long = |at: usize| u32::from_be_bytes([c[at], c[at + 1], c[at + 2], c[at + 3]]) as u64;
            let mut status = [0; STATUS];
            status[..4].copy_from_slice(b"USBS");
            status[4..8].copy_from_slice(&command[4..8]);
            let mut answer = vec![0; if matches!(data, Data::In(..)) { data.len() } else { 0 }];
            let blocks = memory.base.len() / 512;
            match c[0] {
                0x12 => answer[..5.min(data.len())].copy_from_slice(&[0, 0x80, 0, 0, 31][..5.min(data.len())]),
                0x25 => answer[..8].copy_from_slice(&[(blocks as u32 - 1).to_be_bytes(), 512u32.to_be_bytes()].concat()),
                0x28 => {
                    for (i, b) in answer.as_chunks_mut::<512>().0.iter_mut().enumerate() {
                        match memory.get(long(2) + i as u64) {
                            Some(block) => *b = block,
                            None => status[12] = 1,
                        }
                    }
                }
                0x2A => {
                    if let Data::Out(pages, len) = &data {
                        for i in 0..len / 512 {
                            let at = long(2) + i as u64;
                            assert!((at as usize) < blocks, "written past the end");
                            memory.changed.borrow_mut().insert(at, pages[i / 8].0.as_chunks::<512>().0[i % 8]);
                        }
                    }
                }
                _ => {}
            }
            if let Data::In(pages, _) = &mut data {
                pages.iter_mut().zip(answer.chunks(4096)).for_each(|(p, a)| p.0[..a.len()].copy_from_slice(a));
            }
            let got = data.len();
            Answer::Outcome(Outcome { data, got, status: Ok((status, STATUS)) })
        }
    }
}

/// The games on a damaged card, and what is loaded of them.
fn library(data: &[u8]) {
    use flyback_games::{Files, Library, Load, State};
    let (memory, _) = image(&FAT32, data);
    let mut list = Library::new();
    let Ok(mut files) = Files::new(memory) else { return };
    for _ in 0..2 {
        list.read();
        for step in 0.. {
            if list.state() != State::Reading {
                break;
            }
            assert!(step < TURNS, "it doesn't end");
            BLOCKS.set(0);
            _ = list.step(&mut files);
            // It looks for the first folders in one go.
            assert!(BLOCKS.get() <= if step == 0 { 2100 } else { STEP + 2 }, "{} blocks in one step", BLOCKS.get());
        }
    }
    let mut buffer = vec![0; 100_000];
    for i in 0..list.len().min(20) {
        let game = list.get(i).unwrap();
        assert_eq!(list.place(game.id), Some(i));
        for disk in list.disks(game.id) {
            let mut load = Load::new(disk.stored);
            for step in 0.. {
                assert!(step < TURNS, "it doesn't end");
                if load.step(&mut files, &mut buffer).unwrap_or(true) {
                    break;
                }
            }
            assert!(load.got() <= buffer.len());
        }
    }
}

/// A card of 1 GB as the image has left it.
static CARD: LazyLock<Base> = LazyLock::new(|| {
    let volume = volume(&["mkfs.fat", "-F32", "-s1", "-n", "FLYBACK", "-i", "1234ABCD"], 67_000);
    let mut d = vec![0; 2048 * 512];
    d[256..288].copy_from_slice(flyback_grow::FRESH);
    d[450] = 0x0C;
    d[454..458].copy_from_slice(&2048u32.to_le_bytes());
    d[458..462].copy_from_slice(&(volume.len() as u32 / 512).to_le_bytes());
    d[510..512].copy_from_slice(&[0x55, 0xAA]);
    d.extend(volume);
    base(d)
});
const CARD_BLOCKS: u64 = 1 << 21;

struct Card {
    memory: Memory,
    moved: usize,
}

impl Card {
    fn blocks(&mut self, at: u32, len: usize) -> Range<u64> {
        assert!(len > 0 && len.is_multiple_of(512) && len <= flyback_grow::MOST * 512 && at as u64 + len as u64 / 512 <= CARD_BLOCKS, "{len} bytes at {at}");
        self.moved += len / 512;
        // Everything a few times.
        assert!(self.moved < 1 << 20, "it doesn't end");
        at as u64..at as u64 + len as u64 / 512
    }
}

impl flyback_grow::Disk for Card {
    type Error = ();

    fn read(&mut self, at: u32, data: &mut [u8]) -> Result<(), ()> {
        let blocks = self.blocks(at, data.len());
        for (block, at) in data.as_chunks_mut::<512>().0.iter_mut().zip(blocks) {
            *block = self.memory.changed.borrow().get(&at).copied().or_else(|| self.memory.get(at)).unwrap_or([0; 512]);
        }
        Ok(())
    }

    fn write(&mut self, at: u32, data: &[u8]) -> Result<(), ()> {
        let blocks = self.blocks(at, data.len());
        self.memory.changed.borrow_mut().extend(blocks.zip(data.as_chunks::<512>().0.iter().copied()));
        Ok(())
    }

    fn settle(&mut self) -> Result<(), ()> {
        Ok(())
    }
}

fn grow(data: &[u8]) {
    use flyback_grow::{Start, ask, plan, start};
    let (memory, how) = image(&CARD, data);
    let mut card = Card { memory, moved: 0 };
    _ = plan(&mut card, CARD_BLOCKS);
    if how & 1 == 0 {
        _ = ask(&mut card, CARD_BLOCKS);
    }
    let done = start(&mut card, CARD_BLOCKS, Some(1), &mut |_| ());
    if done == Ok(Start::Restart) {
        assert_eq!(start(&mut card, CARD_BLOCKS, Some(2), &mut |_| ()), Ok(Start::Grown));
        // It goes on as any other card.
        assert_eq!(start(&mut card, CARD_BLOCKS, Some(1), &mut |_| ()), Ok(Start::Nothing(None)));
    }
}

fn talks() -> Vec<Vec<u8>> {
    // Good answers all the way, with a size, and blocks of a table.
    let mut good = vec![0, 0, 31, 0, 0x80, 0, 0, 31];
    good.resize(200, 0);
    vec![good, vec![0; 2000], (0..2000).map(|i| (i % 7 == 0) as u8 * i as u8).collect()]
}

/// Each answer begins with a byte that says what is wrong with it.
fn talk(data: &[u8]) {
    let mut input = Input(data);
    let (mut drive, mut now, mut looks, mut disks) = (Drive::new(), 0, Vec::new(), Vec::new());
    for turn in 0..3000 {
        now += 1000 + 100_000 * (turn % 50 == 0) as u64;
        if let Some(disk) = drive.take_found() {
            looks.push(Look::new(disk.clone()));
            disks.push(disk);
        }
        looks.retain_mut(|l| l.poll().is_pending());
        if turn % 100 == 99 {
            for d in &disks {
                _ = d.write(turn as u64 % 7, &[1; 512]);
                _ = (d.barrier(), d.is_stored());
            }
        }
        _ = (drive.states(), drive.name(), drive.take_log());
        let Some(job) = drive.poll(now) else { continue };
        let how = input.byte();
        let broken = |how: u8| Broken { stage: [Stage::Command, Stage::Data, Stage::Status][how as usize % 3], why: [Why::Stall, Why::Failed, Why::Timeout][how as usize / 3 % 3] };
        drive.answer(match job {
            Job::Restart => break,
            Job::Units => Answer::Units((how & 1 == 0).then(|| input.byte())),
            Job::Clear(_) | Job::Reset => Answer::Done(how & 7 != 7),
            _ if how == 0xFF => Answer::Done(true),
            Job::Status { .. } => Answer::Outcome(Outcome { data: Data::None, got: 0, status: if how & 1 == 0 { Err(broken(how >> 1)) } else { Ok(([how; STATUS], how as usize)) } }),
            Job::Exchange { command, mut data, .. } => {
                let mut status = [0; STATUS];
                status[..4].copy_from_slice(b"USBS");
                status[4..8].copy_from_slice(&command[4..8]);
                let mut got = data.len();
                if let Data::In(pages, len) = &mut data {
                    let some = input.take([8, 36, 18, 64][how as usize & 3].min(*len));
                    pages[0].0[..some.len()].copy_from_slice(some);
                    if command[15] == 0x25 && how & 4 == 0 {
                        pages[0].0[..8].copy_from_slice(&[0, 1, 0, 0, 0, 0, 2, 0]);
                    }
                }
                let status = match how >> 3 {
                    1 => Err(broken(input.byte())),
                    2 => Ok((status, input.byte() as usize)),
                    3 => {
                        got = input.word() as usize * 9;
                        Ok((status, STATUS))
                    }
                    4 => {
                        status[8..].copy_from_slice(&[input.byte(), input.byte(), input.byte(), input.byte(), input.byte()]);
                        Ok((status, STATUS))
                    }
                    5 => Ok(([input.byte(); STATUS], STATUS)),
                    _ => Ok((status, STATUS)),
                };
                Answer::Outcome(Outcome { data, got, status })
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_example_grows() {
        let mut card = Card { memory: image(&CARD, &seeds(&CARD)[0]).0, moved: 0 };
        assert_eq!(flyback_grow::start(&mut card, CARD_BLOCKS, Some(1), &mut |_| ()), Ok(flyback_grow::Start::Restart));
    }
}
