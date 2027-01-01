//! On cards in memory that forget, wrap around, lose what they had in their cache, and with the power going after every single block. What is on them is
//! read by a reader of its own, by fsck.fat and by mtools.

use flyback_grow::{BLOCK, Disk, FRESH, Layout, MOST, Place, Progress, Reason, Start, ask, plan, start};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::Command;

type Block = [u8; BLOCK];
const GB: u64 = 1 << 21;
const START: u32 = 2048;
/// Of the image since 0.4.0 (scripts/sdcard.sh). It was 64 MB before, which scripts/qemu-test.py still tries.
const OLD_END: u32 = 196_608;
/// Where the note of the old partition is.
const NOTE: u32 = START + 20;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Good,
    /// Has only so many blocks, and counts from the beginning again behind them.
    Wraps(u32),
    /// Forgets what is behind this one.
    Forgets(u32),
    /// Looks at the lower bits only, and forgets what is behind its real end even then.
    Both(u32, u32),
}

#[derive(Debug, PartialEq)]
enum Fault {
    PowerIsOff,
    BadBlock,
}

#[derive(Clone)]
struct Card {
    blocks: u64,
    stored: HashMap<u32, Block>,
    /// Newer than that, and gone or not when the power goes.
    cache: Vec<(u32, Block)>,
    cached: HashMap<u32, Block>,
    kind: Kind,
    bad: HashSet<u32>,
    /// Blocks until the power goes.
    left: Option<usize>,
    /// Every block that was written: where.
    log: Vec<u32>,
    reads: usize,
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n
    }
}

impl Card {
    /// Where a block really is.
    fn real(&self, at: u32) -> Option<u32> {
        match self.kind {
            Kind::Good => Some(at),
            Kind::Wraps(size) => Some(at % size),
            Kind::Forgets(size) => (at < size).then_some(at),
            Kind::Both(size, end) => Some(at % size).filter(|at| *at < end),
        }
    }

    fn get(&self, at: u32) -> Block {
        self.real(at).and_then(|at| self.cached.get(&at).or_else(|| self.stored.get(&at))).copied().unwrap_or([0; BLOCK])
    }

    fn put(&mut self, at: u32, block: Block) {
        self.stored.insert(at, block);
    }

    /// Of what wasn't stored yet each block is there or not, in one of its versions.
    fn lose_power(&mut self, random: &mut Random) {
        for (at, block) in std::mem::take(&mut self.cache) {
            if random.below(2) == 0 {
                self.stored.insert(at, block);
            }
        }
        self.cached.clear();
        self.left = None;
    }
}

impl Disk for Card {
    type Error = Fault;
    fn read(&mut self, at: u32, data: &mut [u8]) -> Result<(), Fault> {
        assert!(!data.is_empty() && data.len().is_multiple_of(BLOCK) && data.len() <= MOST * BLOCK && at as u64 + (data.len() / BLOCK) as u64 <= self.blocks, "{at}");
        self.reads += data.len() / BLOCK;
        for (block, at) in data.chunks_mut(BLOCK).zip(at..) {
            if self.left == Some(0) {
                return Err(Fault::PowerIsOff);
            }
            if self.bad.contains(&at) {
                return Err(Fault::BadBlock);
            }
            block.copy_from_slice(&self.get(at));
        }
        Ok(())
    }
    fn write(&mut self, at: u32, data: &[u8]) -> Result<(), Fault> {
        assert!(!data.is_empty() && data.len().is_multiple_of(BLOCK) && data.len() <= MOST * BLOCK && at as u64 + (data.len() / BLOCK) as u64 <= self.blocks, "{at}");
        for (block, at) in data.chunks(BLOCK).zip(at..) {
            match &mut self.left {
                Some(0) => return Err(Fault::PowerIsOff),
                Some(left) => *left -= 1,
                None => {}
            }
            if self.bad.contains(&at) {
                return Err(Fault::BadBlock);
            }
            self.log.push(at);
            if let Some(real) = self.real(at) {
                let block = block.try_into().unwrap();
                self.cache.push((real, block));
                self.cached.insert(real, block);
            }
        }
        Ok(())
    }
    fn settle(&mut self) -> Result<(), Fault> {
        if self.left == Some(0) {
            return Err(Fault::PowerIsOff);
        }
        self.stored.extend(self.cache.drain(..));
        self.cached.clear();
        Ok(())
    }
}

/// Contents and time by path; `None`: a folder.
type Tree = BTreeMap<String, (Option<Vec<u8>>, u32)>;

fn two(d: &[u8], at: usize) -> u32 {
    u16::from_le_bytes([d[at], d[at + 1]]) as u32
}

fn four(d: &[u8], at: usize) -> u32 {
    two(d, at) | two(d, at + 2) << 16
}

/// Reads all files of the partition in this entry of the table, without any of the code that is tested.
fn look(card: &Card, entry: usize) -> Result<Tree, String> {
    let table = card.get(0);
    let from = four(&table, 446 + entry * 16 + 8);
    let b = card.get(from);
    if from == 0 || b[510..] != [0x55, 0xAA] || &b[82..87] != b"FAT32" {
        return Err(format!("no file system in partition {}", entry + 1));
    }
    let (per, reserved, len) = (b[13] as u32, two(&b, 14), four(&b, 36));
    let data = from + reserved + 2 * len;
    let clusters = (four(&b, 32) - reserved - 2 * len) / per;
    let next = |c: u32| {
        let value = |table: u32| four(&card.get(from + reserved + table * len + c / 128), c as usize % 128 * 4);
        (value(0) == value(1)).then_some(value(0) & 0x0FFF_FFFF).ok_or(format!("the tables differ at {c}"))
    };
    let mut used = HashSet::new();
    let mut read = |first: u32, twin: bool| -> Result<Vec<u8>, String> {
        let (mut out, mut c) = (vec![], first);
        while c != 0 && c < 0x0FFF_FFF8 {
            if !(2..clusters + 2).contains(&c) || !used.insert(c) && !twin {
                return Err(format!("cluster {c}"));
            }
            (0..per).for_each(|i| out.extend(card.get(data + (c - 2) * per + i)));
            c = next(c)?;
        }
        Ok(out)
    };
    let mut tree = Tree::new();
    let mut folders = vec![(String::new(), read(four(&b, 44), false)?, 0, 0)];
    while let Some((path, content, own, up)) = folders.pop() {
        let mut long: Vec<u16> = vec![];
        for e in content.chunks(32).take_while(|e| e[0] != 0) {
            if e[0] == 0xE5 {
                long.clear();
                continue;
            }
            if e[11] == 15 {
                let part: Vec<u16> = [&e[1..11], &e[14..26], &e[28..32]].iter().flat_map(|p| p.chunks(2)).map(|p| two(p, 0) as u16).collect();
                long.splice(0..0, part);
                continue;
            }
            let first = two(e, 20) << 16 | two(e, 26);
            if e[0] == b'.' {
                if first != if e[1] == b'.' { up } else { own } {
                    return Err(format!("{path}: {first} is no way up"));
                }
                continue;
            }
            let part = |part: &[u8], small: u8| {
                let text = String::from_utf8_lossy(part).trim_end().to_string();
                if e[12] & small != 0 { text.to_lowercase() } else { text }
            };
            let mut name = part(&e[..8], 8) + if e[8] == b' ' || e[11] & 8 != 0 { "" } else { "." } + &part(&e[8..11], 16);
            if !long.is_empty() {
                name = String::from_utf16(&long[..long.iter().position(|u| *u == 0).unwrap_or(long.len())]).map_err(|e| e.to_string())?;
            }
            long.clear();
            let path = format!("{path}/{name}");
            let mut content = read(first, e[12] & 0x40 != 0).map_err(|e| format!("{path}: {e}"))?;
            let time = four(e, 22);
            let there = if e[11] & 8 != 0 {
                tree.insert(format!("LABEL {name}"), (None, time))
            } else if e[11] & 16 != 0 {
                folders.push((path.clone(), content, first, own));
                tree.insert(path, (None, time))
            } else {
                let size = four(e, 28) as usize;
                if content.len() < size {
                    return Err(format!("{path}: {size} bytes, not {}", content.len()));
                }
                content.truncate(size);
                tree.insert(path, (Some(content), time))
            };
            if there.is_some() {
                return Err(format!("{name} is there twice"));
            }
        }
    }
    Ok(tree)
}

fn run(command: &mut Command) -> String {
    let out = command.env("LC_ALL", "C.UTF-8").env("MTOOLS_SKIP_CHECK", "1").output().unwrap_or_else(|e| panic!("{command:?}: {e}"));
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{command:?}: {text}");
    text
}

fn temporary(name: &str) -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(name)
}

/// What the image has on a card of this size: made by the same tools, with clusters of one block, and with some files.
fn image(name: &str, blocks: u64, bytes: usize) -> Card {
    let path = temporary(&format!("{name}.img"));
    let _ = std::fs::remove_file(&path);
    File::create_new(&path).unwrap().set_len(OLD_END as u64 * 512).unwrap();
    // The images up to 0.2.0 called it LUNEO-BEAM.
    let label = if name.starts_with("cut-0") || name == "names" { "LUNEO-BEAM" } else { "FLYBACK" };
    run(Command::new("mkfs.fat").args(["-F", "32", "-s", "1", "-n", label, "--offset", "2048"]).arg(&path).arg(((OLD_END - START) / 2).to_string()));
    let from = path.with_extension("from");
    let _ = std::fs::remove_dir_all(&from);
    let mut random = Random(77);
    let mut data = |len: usize| (0..len).map(|_| random.below(256) as u8).collect::<Vec<u8>>();
    for folder in ["games/c64/A folder with a name that takes three entries of its own", "saves/C64", "empty", "many"] {
        std::fs::create_dir_all(from.join(folder)).unwrap();
    }
    for (path, len) in [
        ("config.txt", 480), ("start4.elf", bytes / 3), ("kernel8.img", bytes / 3), ("games/c64/Übermäßig langer Name.d64", bytes / 6), ("games/empty.txt", 0), ("games/one cluster.bin", 4096),
        ("games/c64/A folder with a name that takes three entries of its own/x", 1), ("saves/C64/12345678.A0", 4097), ("saves/C64/12345678.A1", 512),
    ] {
        std::fs::write(from.join(path), data(len)).unwrap();
    }
    for i in 0..300 {
        std::fs::write(from.join(format!("many/Number {i}")), data(i % 7)).unwrap();
    }
    let at = format!("{}@@1M", path.display());
    let mut names: Vec<_> = std::fs::read_dir(&from).unwrap().map(|f| f.unwrap().path()).collect();
    names.sort();
    // Holes, and a file that lies in many pieces around them.
    run(Command::new("mcopy").args(["-s", "-Q", "-m", "-i", &at]).args(&names).arg("::"));
    run(Command::new("mdel").args(["-i", &at]).args((0..300).step_by(3).map(|i| format!("::/many/Number {i}"))));
    std::fs::write(from.join("pieces.bin"), data(bytes / 6)).unwrap();
    // mtools looks for free clusters from here on.
    let file = File::options().read(true).write(true).open(&path).unwrap();
    file.write_all_at(&3u32.to_le_bytes(), (START as u64 + 1) * 512 + 492).unwrap();
    run(Command::new("mcopy").args(["-Q", "-m", "-i", &at]).arg(from.join("pieces.bin")).arg("::"));
    std::fs::remove_dir_all(&from).unwrap();
    let mut card = Card { blocks, stored: HashMap::new(), cache: vec![], cached: HashMap::new(), kind: Kind::Good, bad: HashSet::new(), left: None, log: vec![], reads: 0 };
    let mut all = vec![0; OLD_END as usize * 512];
    file.read_exact_at(&mut all, 0).unwrap();
    std::fs::remove_file(&path).unwrap();
    for (block, at) in all.chunks(512).zip(0..).filter(|(b, _)| b.iter().any(|b| *b != 0)) {
        card.put(at, block.try_into().unwrap());
    }
    let mut first = [0; 512];
    first[256..288].copy_from_slice(FRESH);
    first[446..458].copy_from_slice(&[0x80, 32, 33, 0, 12, 0x28, 0x20, 8, 0, 8, 0, 0]);
    first[458..462].copy_from_slice(&(OLD_END - START).to_le_bytes());
    first[510..].copy_from_slice(&[0x55, 0xAA]);
    card.put(0, first);
    card
}

fn used_by_a_person(mut card: Card) -> Card {
    let mut first = card.get(0);
    first[256..288].fill(0);
    card.put(0, first);
    card
}

/// What the firmware does: it starts from the partition that it was asked for, or from the first one. Nothing may be missing there.
fn firmware(card: &Card, wanted: Option<u32>, tree: &Tree) -> u32 {
    let partition = wanted.unwrap_or(1);
    let there = look(card, partition as usize - 1).unwrap_or_else(|e| panic!("partition {partition}: {e}"));
    assert!(there == *tree, "partition {partition}");
    assert!(card.cache.is_empty());
    partition
}

/// Starts and restarts until the system runs. `able`: the firmware can start from the new partition.
fn power_on(card: &mut Card, tree: &Tree, able: bool) -> Result<Start, Fault> {
    let mut wanted = None;
    for _ in 0..5 {
        let partition = firmware(card, wanted.take(), tree);
        let done = start(card, card.blocks, Some(partition), &mut |_| ())?;
        match done {
            // Otherwise it stands still, and somebody switches it off and on again.
            Start::Restart => wanted = able.then_some(2),
            done => return Ok(done),
        }
    }
    panic!("restarts for ever");
}

fn is_grown(card: &Card) -> bool {
    let first = card.get(0);
    let place = Layout::new(at(START, OLD_END - START), card.blocks).unwrap();
    let grown = four(&first, 454) == place.from && four(&first, 458) == place.len;
    if grown {
        // One partition, the active one, and none of our marks.
        assert!(first[446] == 0x80 && first[450] == 12 && first[462..510].iter().all(|b| *b == 0) && first[..446].iter().all(|b| *b == 0));
    } else {
        assert_eq!((four(&first, 454), four(&first, 458)), (START, OLD_END - START));
    }
    grown
}

fn at(from: u32, len: u32) -> Place {
    Place { from, len }
}

/// As a file with the first partition only, for other tools; read by fsck.fat, which has nothing to say, and by mtools.
fn others_read(card: &Card, name: &str, tree: &Tree) {
    let path = temporary(&format!("{name}.out"));
    let _ = std::fs::remove_file(&path);
    let file = File::create_new(&path).unwrap();
    let first = card.get(0);
    let (from, len) = (four(&first, 454), four(&first, 458));
    file.set_len(len as u64 * 512).unwrap();
    for (at, block) in card.stored.iter().filter(|(at, _)| (from..from + len).contains(at)) {
        file.write_all_at(block, (at - from) as u64 * 512).unwrap();
    }
    let text = run(Command::new("fsck.fat").arg("-n").arg(&path));
    assert_eq!(text.lines().count(), 2, "{text}");
    let to = path.with_extension("to");
    let _ = std::fs::remove_dir_all(&to);
    std::fs::create_dir(&to).unwrap();
    run(Command::new("mcopy").args(["-s", "-n", "-Q", "-i"]).arg(&path).arg("::/*").arg(&to));
    for (name, (content, _)) in tree.iter().filter(|(n, _)| !n.starts_with("LABEL")) {
        let there = to.join(&name[1..]);
        match content {
            Some(content) if there.is_file() => assert!(std::fs::read(&there).unwrap() == *content, "{name}"),
            _ => assert!(there.is_dir() && content.is_none(), "{name}"),
        }
    }
    std::fs::remove_dir_all(&to).unwrap();
    std::fs::remove_file(&path).unwrap();
}

/// The old partition has only our note more than before, and nobody has written to it.
fn is_as_it_was(card: &Card, before: &Card) {
    for at in (1..OLD_END).filter(|at| *at != NOTE) {
        assert!(card.get(at) == before.get(at), "block {at}");
    }
}

#[test]
fn the_image_has_the_mark() {
    let mark = str::from_utf8(FRESH).unwrap();
    let line = format!("printf '{mark}' | dd of=\"$image\" bs=1 seek=256 conv=notrunc");
    let image = include_str!("../../../scripts/sdcard.sh");
    assert!(image.contains(&line) && image.contains(&format!("\nsectors={OLD_END} ")));
    assert!(include_str!("../../../scripts/qemu-test.py").contains(mark));
}

#[test]
fn every_size() {
    std::thread::scope(|s| {
        for (blocks, per_cluster) in [(2 * GB, 8), (15_523_840, 8), (31_116_288, 16), (62_333_952, 32), (124_735_488, 64), (512 * GB, 64), (4 << 31, 64)] {
            s.spawn(move || {
                let before = image(&format!("size-{blocks}"), blocks, 3_000_000);
                let tree = look(&before, 0).unwrap();
                assert!(tree.len() > 210 && tree.values().filter(|(c, _)| c.is_none()).count() == 8, "{:?}", tree.keys());
                let mut card = before.clone();
                assert_eq!(power_on(&mut card, &tree, true), Ok(Start::Grown), "{blocks}");
                assert!(is_grown(&card));
                is_as_it_was(&card, &before);
                assert_eq!(card.get(OLD_END)[13], per_cluster);
                others_read(&card, &format!("size-{blocks}"), &tree);
                // From now on it costs two blocks to know that nothing is to be done.
                (card.reads, card.log) = (0, vec![]);
                assert_eq!(power_on(&mut card, &tree, true), Ok(Start::Nothing(None)));
                assert!(card.reads == 2 && card.log.is_empty());
                assert_eq!(plan(&mut card, blocks), Err(flyback_grow::Error::Stays(Reason::NothingToGain)));
            });
        }
    });
}

/// The power goes after every single block, and what the card hadn't stored yet is there or not. Whatever is on the card then: the Pi starts from it
/// with all files, and the next starts bring it to its end. `again`: in the middle of those, too.
fn cut_everywhere(part: usize, parts: usize, asked: bool) {
    let mut before = image(&format!("cut-{part}-{asked}"), 2 * GB, 200_000);
    if asked {
        before = used_by_a_person(before);
        ask(&mut before, 2 * GB).unwrap();
    }
    let tree = look(&before, 0).unwrap();
    let mut card = before.clone();
    card.log.clear();
    assert_eq!(power_on(&mut card, &tree, true), Ok(Start::Grown));
    let all = card.log.len();
    assert!(card.log.iter().filter(|at| **at == 0).count() == 2 && card.log.iter().all(|at| [0, NOTE].contains(at) || *at >= OLD_END) && all > 700, "{all}");
    let mut random = Random(4711 + part as u64);
    let (mut grown, mut stayed) = (0, 0);
    for left in (part..=all).step_by(parts) {
        let mut card = before.clone();
        card.left = Some(left);
        let mut first = power_on(&mut card, &tree, true);
        assert!(first == Err(Fault::PowerIsOff) || left == all, "{left}: {first:?}");
        card.lose_power(&mut random);
        // Sometimes again soon after.
        if left % 3 == 0 {
            card.left = Some(random.below(all));
            first = power_on(&mut card, &tree, true);
            if card.left == Some(0) {
                assert_eq!(first, Err(Fault::PowerIsOff));
            }
            card.lose_power(&mut random);
        }
        let last = power_on(&mut card, &tree, true).unwrap();
        assert!(matches!(last, Start::Grown | Start::Nothing(None) | Start::Stays(Reason::NoStart)), "{left}: {last:?}");
        is_as_it_was(&card, &before);
        if is_grown(&card) { grown += 1 } else { stayed += 1 }
        assert_eq!(look(&card, 0).as_ref(), Ok(&tree));
        assert!(asked || is_grown(&card), "{left}: a fresh card goes on until it has grown");
        // And it is over.
        card.log.clear();
        assert_eq!(power_on(&mut card, &tree, true), Ok(Start::Nothing(None)));
        assert!(card.log.is_empty());
    }
    // What a person has asked for isn't begun again by itself.
    assert!(if asked { stayed > 100 } else { grown > 100 && stayed == 0 }, "{grown} {stayed}");
}

#[test]
fn the_power_goes_after_every_block() {
    std::thread::scope(|s| (0..4).for_each(|part| _ = s.spawn(move || cut_everywhere(part, 4, false))));
}

#[test]
fn the_power_goes_after_every_block_of_a_card_in_use() {
    std::thread::scope(|s| (0..4).for_each(|part| _ = s.spawn(move || cut_everywhere(part, 4, true))));
}

/// Then the card isn't even asked: `read` ends the test for a block that it doesn't have.
#[test]
fn a_partition_that_ends_behind_the_card() {
    for (from, len) in [(5 << 20, 4000), (START, 3 << 20), (u32::MAX - 5, 5)] {
        let mut card = Card { blocks: GB, stored: HashMap::new(), cache: Vec::new(), cached: HashMap::new(), kind: Kind::Good, bad: HashSet::new(), left: None, log: Vec::new(), reads: 0 };
        let mut first = [0; BLOCK];
        first[256..288].copy_from_slice(FRESH);
        first[450] = 0x0C;
        first[454..462].copy_from_slice(&[from, len].map(u32::to_le_bytes).concat());
        first[510..].copy_from_slice(&[0x55, 0xAA]);
        card.put(0, first);
        assert_eq!(start(&mut card, GB, Some(1), &mut |_| ()), Ok(Start::Nothing(None)));
        assert!(card.reads == 1 && card.log.is_empty() && plan(&mut card, GB).is_err() && ask(&mut card, GB).is_err());
    }
}

/// Cards that say they have 64 GB.
#[test]
fn cards_that_lie() {
    let blocks = 124_735_488;
    let g = GB as u32;
    let before = image("lie", blocks, 200_000);
    let tree = look(&before, 0).unwrap();
    for kind in [
        Kind::Wraps(g / 4), Kind::Wraps(2 * g), Kind::Wraps(4 * g), Kind::Wraps(8 * g), Kind::Wraps(32 * g), Kind::Forgets(4 * g), Kind::Forgets(15_523_840), Kind::Forgets(59 * g), Kind::Forgets(blocks as u32 - 5000),
        Kind::Both(8 * g, 7 * g), Kind::Both(32 * g, 29 * g), Kind::Both(8 * g, g / 5),
    ] {
        let mut card = before.clone();
        card.kind = kind;
        let done = power_on(&mut card, &tree, true).unwrap();
        assert!(matches!(done, Start::Stays(Reason::Smaller) | Start::Nothing(Some(Reason::Smaller))), "{kind:?}: {done:?}");
        assert!(!is_grown(&card));
        is_as_it_was(&card, &before);
        assert!(card.log.iter().all(|at| *at != 0) && card.log.len() < 200);
        // All others are again as they were, too.
        for (at, block) in card.stored.iter().filter(|(at, _)| **at != NOTE) {
            assert!(*block == before.get(*at), "{kind:?}: {at}");
        }
        card.log.clear();
        assert_eq!(power_on(&mut card, &tree, true), Ok(Start::Nothing(None)));
        assert!(card.log.is_empty());
        // Whoever has heard of it and wants it all the same.
        ask(&mut card, blocks).unwrap();
        assert_eq!(plan(&mut card, blocks).unwrap().last, Some(Reason::Smaller));
        assert_eq!(power_on(&mut card, &tree, true), Ok(Start::Stays(Reason::Smaller)), "{kind:?}");
        is_as_it_was(&card, &before);
        // The power goes while it is being found out.
        for left in 0..60 {
            let mut card = before.clone();
            (card.kind, card.left) = (kind, Some(left));
            let _ = power_on(&mut card, &tree, true);
            card.lose_power(&mut Random(left as u64 + 1));
            is_as_it_was(&card, &before);
            assert!(!is_grown(&card));
        }
    }
    // No power of two, which nobody has seen yet: the beginning is hit, and repaired.
    for size in [3 * g + 12_345, 7 * g + 1, 50_000_000, 62_333_952] {
        let mut card = before.clone();
        card.kind = Kind::Wraps(size);
        let done = power_on(&mut card, &tree, true).unwrap();
        // If it wasn't found out the card is whole, too, as far as anything is on it.
        assert!(matches!(done, Start::Stays(Reason::Smaller) | Start::Grown), "{size}: {done:?}");
        assert_eq!(look(&card, 0).as_ref(), Ok(&tree), "{size}: {done:?}");
    }
}

#[test]
fn bad_blocks() {
    let before = image("bad", 4 * GB, 200_000);
    let tree = look(&before, 0).unwrap();
    let mut card = before.clone();
    power_on(&mut card, &tree, true).unwrap();
    let all: Vec<u32> = card.log.iter().copied().filter(|at| *at >= OLD_END).collect();
    for bad in all.iter().step_by(all.len() / 150 + 1).chain(&all[..5]).chain(&all[all.len() - 5..]) {
        let mut card = before.clone();
        card.bad.insert(*bad);
        assert_eq!(power_on(&mut card, &tree, true), Err(Fault::BadBlock), "{bad}");
        // It is tried some times, and then no more.
        let later: Vec<_> = (0..4).map(|_| power_on(&mut card, &tree, true)).collect();
        assert_eq!(later[2..], [Ok(Start::Nothing(None)), Ok(Start::Nothing(None))], "{bad}");
        assert!(!is_grown(&card));
        is_as_it_was(&card, &before);
    }
    // One of the old ones: whoever can't read a file can't copy it.
    let (at, i) = entry(&before, b"KERNEL8 IMG");
    let (block, first) = (before.get(at), before.get(START));
    let place = START + 32 + 2 * four(&first, 36) + (two(&block, i + 20) << 16 | two(&block, i + 26)) + 5 - 2;
    let mut card = before.clone();
    card.bad.insert(place);
    assert_eq!(start(&mut card, 4 * GB, Some(1), &mut |_| ()), Err(Fault::BadBlock));
    assert!(!is_grown(&card));
}

/// Gives back something else than was written, now and then, or only much later.
#[test]
fn a_card_that_gets_it_wrong() {
    struct Wrong(Card, u32, usize);
    impl Disk for Wrong {
        type Error = Fault;
        fn read(&mut self, at: u32, data: &mut [u8]) -> Result<(), Fault> {
            self.0.read(at, data)
        }
        fn write(&mut self, at: u32, data: &[u8]) -> Result<(), Fault> {
            let mut data = data.to_vec();
            if (at..at + (data.len() / 512) as u32).contains(&self.1) {
                data[(self.1 - at) as usize * 512 + self.2] ^= 4;
            }
            self.0.write(at, &data)
        }
        fn settle(&mut self) -> Result<(), Fault> {
            self.0.settle()
        }
    }
    let before = image("wrong", 4 * GB, 200_000);
    let tree = look(&before, 0).unwrap();
    let mut card = before.clone();
    power_on(&mut card, &tree, true).unwrap();
    let mut found = 0;
    let used: Vec<u32> = card.log.iter().copied().filter(|at| *at >= OLD_END).collect();
    for (i, at) in used.iter().enumerate().step_by(used.len() / 300 + 1) {
        let mut wrong = Wrong(before.clone(), *at, i * 37 % 512);
        let done = start(&mut wrong, 4 * GB, Some(1), &mut |_| ()).unwrap();
        is_as_it_was(&wrong.0, &before);
        match done {
            Start::Stays(Reason::Faulty | Reason::Smaller) => found += 1,
            // Behind the end of a file, or of a folder.
            Start::Restart => assert_eq!(look(&wrong.0, 1).as_ref(), Ok(&tree), "{at}"),
            done => panic!("{at}: {done:?}"),
        }
    }
    assert!(found > 100, "{found}");
}

#[test]
fn the_firmware_cant_start_from_there() {
    let before = image("firmware", 4 * GB, 200_000);
    let tree = look(&before, 0).unwrap();
    let mut card = before.clone();
    // Each time somebody has to switch it off and on: not for ever.
    assert_eq!(power_on(&mut card, &tree, false), Ok(Start::Stays(Reason::NoStart)));
    assert!(!is_grown(&card));
    is_as_it_was(&card, &before);
    assert_eq!(card.log.iter().filter(|at| **at == 0).count(), 6);
    card.log.clear();
    assert_eq!(power_on(&mut card, &tree, false), Ok(Start::Nothing(None)));
    assert!(card.log.is_empty() && card.get(0) == before.get(0));
    // One who asked is told at once.
    let mut card = used_by_a_person(before.clone());
    ask(&mut card, 4 * GB).unwrap();
    card.log.clear();
    assert_eq!(power_on(&mut card, &tree, false), Ok(Start::Stays(Reason::NoStart)));
    assert_eq!(card.log.iter().filter(|at| **at == 0).count(), 2);
    assert_eq!(plan(&mut card, 4 * GB).unwrap().last, Some(Reason::NoStart));
}

#[test]
fn a_bootloader_that_says_nothing() {
    let before = image("silent", 4 * GB, 100_000);
    let mut card = before.clone();
    assert_eq!(start(&mut card, 4 * GB, None, &mut |_| ()), Ok(Start::Nothing(Some(Reason::OldLoader))));
    assert!(card.log.is_empty());
    let mut card = used_by_a_person(before);
    ask(&mut card, 4 * GB).unwrap();
    card.log.clear();
    assert_eq!(start(&mut card, 4 * GB, None, &mut |_| ()), Ok(Start::Stays(Reason::OldLoader)));
    assert_eq!(card.log, [NOTE]);
    assert_eq!(start(&mut card, 4 * GB, None, &mut |_| ()), Ok(Start::Nothing(None)));
}

#[test]
fn only_if_it_is_certain() {
    let blocks = 4 * GB;
    let before = image("certain", blocks, 100_000);
    let tree = look(&before, 0).unwrap();
    let never = |what: &str, change: &dyn Fn(&mut Card), tells: Option<Reason>, asked: Option<Reason>| {
        let mut card = before.clone();
        change(&mut card);
        let was = card.clone();
        let done = start(&mut card, was.blocks, Some(1), &mut |_| ()).unwrap();
        assert_eq!(done, Start::Nothing(tells), "{what}");
        assert!(card.log.iter().all(|at| *at == NOTE), "{what}");
        (1..OLD_END).filter(|at| *at != NOTE).for_each(|at| assert!(card.get(at) == was.get(at)));
        // Not looked for again.
        (card.reads, card.log) = (0, vec![]);
        assert_eq!(start(&mut card, was.blocks, Some(1), &mut |_| ()).unwrap(), Start::Nothing(None), "{what}");
        assert!(card.log.is_empty() && card.reads <= 2, "{what}");
        // A person may want it all the same, or not.
        assert_eq!(ask(&mut card, was.blocks).err(), asked.map(flyback_grow::Error::Stays), "{what}");
    };
    let set = |at: u32, place: usize, data: &'static [u8]| move |card: &mut Card| {
        let mut block = card.get(at);
        block[place..][..data.len()].copy_from_slice(data);
        card.put(at, block);
    };
    never("without a mark", &set(0, 256, &[0; 32]), None, None);
    never("another name", &set(START, 71, b"MY CARD    "), Some(Reason::OtherTable), None);
    never("a second partition", &set(0, 462, &[0, 1, 1, 1, 0x83, 1, 1, 1, 0, 0, 8, 0, 0, 0, 8, 0]), None, Some(Reason::OtherTable));
    never("something in the last entry", &set(0, 494 + 4, &[5]), None, Some(Reason::OtherTable));
    never("another kind", &set(0, 450, &[0x83]), None, Some(Reason::OtherTable));
    never("a GPT", &set(0, 450, &[0xEE]), None, Some(Reason::OtherTable));
    never("the head of a GPT", &set(1, 0, b"EFI PART"), Some(Reason::SomethingBehind), None);
    never("the end of a GPT", &set(blocks as u32 - 1, 0, b"EFI PART"), Some(Reason::SomethingBehind), None);
    never("no table", &set(0, 510, &[0, 0]), None, Some(Reason::OtherTable));
    never("ext4", &set(532_480 + 2, 56, &[0x53, 0xEF]), Some(Reason::SomethingBehind), None);
    never("LUKS", &set(1_056_768, 0, b"LUKS"), Some(Reason::SomethingBehind), None);
    never("exFAT", &|card| { set(OLD_END, 3, b"EXFAT   ")(card); set(OLD_END, 510, &[0x55, 0xAA])(card) }, Some(Reason::SomethingBehind), None);
    never("small", &|card| card.blocks = OLD_END as u64, None, Some(Reason::NothingToGain));
    never("256 MB", &|card| card.blocks = GB / 4, None, Some(Reason::NothingToGain));

    // The image is written to a card that has grown before: its files are still there. Only a person can say that nobody needs them.
    let mut card = before.clone();
    power_on(&mut card, &tree, true).unwrap();
    card.stored.extend(before.stored.iter().filter(|(at, _)| **at < OLD_END));
    card.stored.remove(&NOTE);
    assert_eq!(power_on(&mut card, &tree, true), Ok(Start::Nothing(Some(Reason::SomethingBehind))));
    assert!(!is_grown(&card));
    ask(&mut card, blocks).unwrap();
    assert_eq!(power_on(&mut card, &tree, true), Ok(Start::Grown));
    assert!(is_grown(&card));
    others_read(&card, "certain", &tree);

    // A trial that isn't ours, or not from here.
    let mut card = before.clone();
    set(0, 256, &[0; 32])(&mut card);
    set(0, 462, &[0, 0, 0, 0, 12, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0x10, 0])(&mut card);
    assert_eq!(start(&mut card, blocks, Some(2), &mut |_| ()), Ok(Start::Nothing(None)));
    // Somebody has set the bootloader to another partition.
    let mut card = before.clone();
    assert_eq!(start(&mut card, blocks, Some(3), &mut |_| ()), Ok(Start::Nothing(None)));
    assert!(card.log.is_empty());
}

/// A place in the tables or folders of the old partition: the entry whose short name begins like this.
fn entry(card: &Card, name: &[u8]) -> (u32, usize) {
    let mut all: Vec<u32> = card.stored.keys().copied().filter(|at| (START + 32..OLD_END).contains(at)).collect();
    all.sort_unstable();
    all.iter().find_map(|at| card.get(*at).chunks(32).position(|e| e.starts_with(name) && e[11] & 0xC0 == 0 && e[11] != 15).map(|i| (*at, i * 32))).unwrap()
}

#[test]
fn what_a_power_cut_has_left() {
    let before = used_by_a_person(image("twins", 4 * GB, 100_000));
    let tree = look(&before, 0).unwrap();
    // Two names for one file, both marked, as while it is moved.
    let mut card = before.clone();
    let ((block, at), (other, to)) = (entry(&card, b"KERNEL8 IMG"), entry(&card, b"CONFIG  TXT"));
    let (mut a, content) = (card.get(block), tree["/kernel8.img"].clone());
    a[at + 12] |= 0x40;
    card.put(block, a);
    let mut b = card.get(other);
    let (first, size) = (a[at + 20..at + 28].to_vec(), a[at + 28..at + 32].to_vec());
    b[to + 12] |= 0x40;
    b[to + 20..to + 28].copy_from_slice(&first);
    b[to + 28..to + 32].copy_from_slice(&size);
    card.put(other, b);
    let twins = look(&card, 0).unwrap();
    assert!(twins["/config.txt"].0 == content.0);
    ask(&mut card, 4 * GB).unwrap();
    assert_eq!(power_on(&mut card, &twins, true), Ok(Start::Grown));
    // Each has its own now, and other tools see nothing special.
    others_read(&card, "twins", &twins);
    // Without the mark it is damage: nothing happens.
    let mut card = before.clone();
    b[to + 12] &= !0x40;
    card.put(other, b);
    ask(&mut card, 4 * GB).unwrap();
    assert_eq!(start(&mut card, 4 * GB, Some(1), &mut |_| ()), Ok(Start::Stays(Reason::Damaged)));
    // A chain that ends too early, one that leads nowhere, and one that never ends.
    for value in [0x0FFF_FFFFu32, 0, 0x0FFF_0000] {
        let mut card = before.clone();
        let first = two(&a, at + 20) << 16 | two(&a, at + 26);
        let mut table = card.get(START + 32 + (first + 3) / 128);
        table[(first + 3) as usize % 128 * 4..][..4].copy_from_slice(&value.to_le_bytes());
        card.put(START + 32 + (first + 3) / 128, table);
        ask(&mut card, 4 * GB).unwrap();
        assert_eq!(start(&mut card, 4 * GB, Some(1), &mut |_| ()), Ok(Start::Stays(Reason::Damaged)), "{value:x}");
        assert!(!is_grown(&card));
    }
    let mut card = before.clone();
    let root = card.get(START + 32);
    let mut table = root;
    table[8..12].copy_from_slice(&2u32.to_le_bytes());
    card.put(START + 32, table);
    ask(&mut card, 4 * GB).unwrap();
    assert_eq!(start(&mut card, 4 * GB, Some(1), &mut |_| ()), Ok(Start::Stays(Reason::Damaged)));
    // Whatever is there: an answer, and the table as it was.
    let mut random = Random(std::env::var("SEED").map_or(5, |s| s.parse().unwrap()));
    let mut places: Vec<u32> = before.stored.keys().copied().filter(|at| (START..START + 4000).contains(at)).collect();
    places.sort_unstable();
    for round in 0..200 {
        let mut card = before.clone();
        for _ in 0..1 + round % 5 {
            let at = places[random.below(places.len())];
            let mut block = card.get(at);
            block[random.below(512)] = random.below(256) as u8;
            card.put(at, block);
        }
        let _ = ask(&mut card, 4 * GB);
        if start(&mut card, 4 * GB, Some(1), &mut |_| ()) == Ok(Start::Restart) {
            // What this reader can't read is as it was, or better: it looks at more than what counts.
            if let Ok(old) = look(&card, 0) {
                let new = look(&card, 1);
                // The contents: of a long name that isn't whole each system reads something else.
                let all = |tree: &Tree| {
                    let mut all: Vec<_> = tree.values().cloned().collect();
                    all.sort_unstable();
                    all
                };
                assert!(new.as_ref().is_ok_and(|new| all(new) == all(&old)), "{round}: {:?}", new.err());
            }
        }
    }
    // With rules of its own for the firmware.
    let mut card = before.clone();
    let (at, i) = entry(&card, b"START4  ELF");
    let mut block = card.get(at);
    block[i..i + 11].copy_from_slice(b"AUTOBOOTTXT");
    card.put(at, block);
    ask(&mut card, 4 * GB).unwrap();
    assert_eq!(start(&mut card, 4 * GB, Some(1), &mut |_| ()), Ok(Start::Stays(Reason::OwnRules)));
}

/// A card of 2 GB that has grown is copied to a larger one.
/// Folders with two names in each other, of which a power cut leaves one: together they look like far more than there is room for in the memory.
#[test]
fn names_without_end() {
    let before = used_by_a_person(image("names", 4 * GB, 100_000));
    let mut card = before.clone();
    let (block, at) = entry(&card, b"MANY       ");
    let mut many = card.get(block);
    many[at + 12] |= 0x40;
    card.put(block, many);
    let own: Block = many;
    let first = u16::from_le_bytes([own[at + 26], own[at + 27]]) as u32 | (u16::from_le_bytes([own[at + 20], own[at + 21]]) as u32) << 16;
    // Every entry in the folder's first block is the folder itself.
    let b = card.get(START);
    let data = START + two(&b, 14) + 2 * four(&b, 36);
    let mut inside = card.get(data + first - 2);
    for entry in inside.chunks_mut(32).skip(2) {
        entry.copy_from_slice(&own[at..at + 32]);
    }
    card.put(data + first - 2, inside);
    ask(&mut card, 4 * GB).unwrap();
    let asked = card.clone();
    card.reads = 0;
    assert_eq!(start(&mut card, 4 * GB, Some(1), &mut |_| ()), Ok(Start::Stays(Reason::TooFull)));
    // As much as four times the partition, and no more.
    assert!(card.reads < 4 * OLD_END as usize + 100_000, "{}", card.reads);
    is_as_it_was(&card, &asked);
}

#[test]
fn grown_twice() {
    let mut card = image("twice", GB, 300_000);
    let tree = look(&card, 0).unwrap();
    assert_eq!(power_on(&mut card, &tree, true), Ok(Start::Grown));
    let before = card.clone();
    card.blocks = 32 * GB;
    let plan = plan(&mut card, 32 * GB).unwrap();
    assert!(plan.now == (GB - OLD_END as u64) * 512 && plan.then > 30 << 30 && plan.last.is_none());
    assert_eq!(power_on(&mut card, &tree, true), Ok(Start::Nothing(None)));
    ask(&mut card, 32 * GB).unwrap();
    assert_eq!(power_on(&mut card, &tree, true), Ok(Start::Grown));
    assert_eq!(four(&card.get(0), 454), GB as u32);
    assert_eq!(look(&card, 0).as_ref(), Ok(&tree));
    (0..GB as u32).filter(|at| ![0, OLD_END + 20].contains(at)).for_each(|at| assert!(card.get(at) == before.get(at)));
    others_read(&card, "twice", &tree);
}

#[test]
fn how_far_it_is() {
    let mut card = image("far", 32 * GB, 6_000_000);
    let (mut last, mut calls) = (Progress::default(), 0);
    assert_eq!(start(&mut card, 32 * GB, Some(1), &mut |p| {
        assert!(p.done >= last.done && p.done <= p.all.max(last.all) && p.done - last.done <= 2 * MOST as u64, "{p:?} after {last:?}");
        (last, calls) = (p, calls + 1);
    }), Ok(Start::Restart));
    assert_eq!(last.done, last.all);
    assert!(calls > 100);
    println!("{calls} calls, {} blocks read, {} written", card.reads, card.log.len());
}
