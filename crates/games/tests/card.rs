//! Reads whole cards made here: FAT16 and FAT32, long names, scattered clusters, and the same cards broken in many ways.

use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx};
use luneo_beam_games::{Error, Files, GameId, Library, Load, State, Stored, System};
use std::{cell::Cell, collections::BTreeMap, rc::Rc, sync::Arc};

const PARTITION: u32 = 2048;

#[derive(Debug, PartialEq, Eq)]
struct Gone;
impl std::fmt::Display for Gone {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("gone")
    }
}
impl std::error::Error for Gone {}

/// Blocks that aren't there are zero.
#[derive(Clone, Default)]
struct Card {
    blocks: BTreeMap<u32, Arc<[u8; 512]>>,
    reads: Rc<Cell<u32>>,
    /// Answers only this often.
    until: Option<u32>,
}

impl BlockDevice for Card {
    type Error = Gone;
    fn read(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), Gone> {
        for (block, i) in blocks.iter_mut().zip(start.0..) {
            self.reads.set(self.reads.get() + 1);
            if self.until.is_some_and(|n| self.reads.get() > n) {
                return Err(Gone);
            }
            block.contents = self.blocks.get(&i).map_or([0; 512], |b| **b);
        }
        Ok(())
    }
    fn write(&self, _: &[Block], _: BlockIdx) -> Result<(), Gone> {
        panic!("a write");
    }
    fn num_blocks(&self) -> Result<BlockCount, Gone> {
        Ok(BlockCount(1 << 20))
    }
}

struct Maker {
    card: Card,
    fat32: bool,
    per_cluster: u32,
    data: u32,
    next: u32,
}

enum Item {
    File(&'static str, Vec<u8>),
    Folder(&'static str, Vec<Item>),
    /// As old systems write it: no long name, and bits for small letters.
    Short(&'static [u8; 11], u8, u8, Vec<u8>),
}
use Item::*;

impl Maker {
    fn card(fat32: bool, per_cluster: u32, items: Vec<Item>) -> Card {
        let clusters = if fat32 { 70_000 } else { 5000 };
        let fat = (clusters * if fat32 { 4 } else { 2u32 }).div_ceil(512) + 1;
        let (reserved, root) = (32, if fat32 { 0 } else { 32 });
        let total = reserved + 2 * fat + root + clusters * per_cluster;
        let mut m = Self { card: Card::default(), fat32, per_cluster, data: PARTITION + reserved + 2 * fat + root, next: 3 };
        let mut mbr = [0; 512];
        mbr[450] = 0x0C;
        mbr[454..458].copy_from_slice(&PARTITION.to_le_bytes());
        mbr[458..462].copy_from_slice(&total.to_le_bytes());
        mbr[510..].copy_from_slice(&[0x55, 0xAA]);
        m.put(0, mbr);
        let mut b = [0; 512];
        b[11..13].copy_from_slice(&512u16.to_le_bytes());
        b[13] = per_cluster as u8;
        b[14..16].copy_from_slice(&(reserved as u16).to_le_bytes());
        b[16] = 2;
        b[32..36].copy_from_slice(&total.to_le_bytes());
        if fat32 {
            b[36..40].copy_from_slice(&fat.to_le_bytes());
            b[44] = 2;
            b[48] = 1;
            let mut info = [0; 512];
            info[..4].copy_from_slice(b"RRaA");
            info[484..488].copy_from_slice(b"rrAa");
            info[488..496].fill(0xFF);
            info[508..].copy_from_slice(&[0, 0, 0x55, 0xAA]);
            m.put(PARTITION + 1, info);
        } else {
            b[17..19].copy_from_slice(&512u16.to_le_bytes());
            b[22..24].copy_from_slice(&(fat as u16).to_le_bytes());
        }
        b[510..].copy_from_slice(&[0x55, 0xAA]);
        m.put(PARTITION, b);
        let data = m.folder(items);
        if fat32 {
            m.chain(2, &data);
        } else {
            m.write(PARTITION + reserved + 2 * fat, &data);
        }
        m.card
    }

    fn put(&mut self, i: u32, block: [u8; 512]) {
        self.card.blocks.insert(i, Arc::new(block));
    }

    fn write(&mut self, from: u32, data: &[u8]) {
        for (i, part) in data.chunks(512).enumerate() {
            let mut block = [0; 512];
            block[..part.len()].copy_from_slice(part);
            self.put(from + i as u32, block);
        }
    }

    fn link(&mut self, cluster: u32, to: u32) {
        let size = if self.fat32 { 4 } else { 2 };
        let (i, at) = (PARTITION + 32 + cluster * size / 512, (cluster * size % 512) as usize);
        let mut block = self.card.blocks.get(&i).map_or([0; 512], |b| **b);
        block[at..at + size as usize].copy_from_slice(&to.to_le_bytes()[..size as usize]);
        self.put(i, block);
    }

    /// Never two clusters next to each other.
    fn chain(&mut self, first: u32, data: &[u8]) {
        let mut cluster = first;
        let mut parts = data.chunks(self.per_cluster as usize * 512).peekable();
        while let Some(part) = parts.next() {
            self.write(self.data + (cluster - 2) * self.per_cluster, part);
            let next = if parts.peek().is_some() { self.take() } else { 0x0FFF_FFFF };
            self.link(cluster, next);
            cluster = next;
        }
    }

    fn take(&mut self) -> u32 {
        self.next += 2;
        self.next - 2
    }

    fn folder(&mut self, items: Vec<Item>) -> Vec<u8> {
        let mut out = Vec::new();
        for (n, item) in items.into_iter().enumerate() {
            let (name, kind, data) = match item {
                File(name, data) => (name, 0x20, data),
                Folder(name, items) => (name, 0x10, self.folder(items)),
                Short(name, small, kind, data) => {
                    let cluster = self.take();
                    self.chain(cluster, &data);
                    out.extend(entry(name, small, kind, cluster, data.len()));
                    continue;
                }
            };
            let short = match name.len() {
                ..=8 if kind == 0x10 => std::array::from_fn(|i| name.as_bytes().get(i).map_or(b' ', u8::to_ascii_uppercase)),
                _ => {
                    let text = format!("F{n:05}~1DAT");
                    <[u8; 11]>::try_from(text.as_bytes()).unwrap()
                }
            };
            let sum = short.iter().fold(0u8, |s, b| s.rotate_right(1).wrapping_add(*b));
            let mut letters: Vec<u16> = name.encode_utf16().collect();
            if !letters.len().is_multiple_of(13) {
                letters.push(0);
            }
            while !letters.len().is_multiple_of(13) {
                letters.push(0xFFFF);
            }
            let count = letters.len() / 13;
            for (i, part) in letters.chunks(13).enumerate().rev() {
                let mut e = [0; 32];
                (e[0], e[11], e[13]) = (i as u8 + 1 + if i + 1 == count { 0x40 } else { 0 }, 0x0F, sum);
                for (l, at) in part.iter().zip([1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30]) {
                    e[at..at + 2].copy_from_slice(&l.to_le_bytes());
                }
                out.extend(e);
            }
            let cluster = self.take();
            let size = if kind == 0x10 { 0 } else { data.len() };
            self.chain(cluster, &data);
            out.extend(entry(&short, 0, kind, cluster, size));
            if n % 3 == 0 {
                // One that was deleted
                out.extend([0xE5; 32]);
            }
        }
        out
    }
}

fn entry(name: &[u8; 11], small: u8, kind: u8, cluster: u32, size: usize) -> [u8; 32] {
    let mut e = [0; 32];
    e[..11].copy_from_slice(name);
    (e[11], e[12]) = (kind, small);
    e[20..22].copy_from_slice(&cluster.to_le_bytes()[2..]);
    e[26..28].copy_from_slice(&cluster.to_le_bytes()[..2]);
    e[28..].copy_from_slice(&(size as u32).to_le_bytes());
    e
}

fn bytes(len: usize, seed: u32) -> Vec<u8> {
    (0..len as u32).map(|i| (i.wrapping_mul(seed | 1).wrapping_mul(2_654_435_761) >> 13) as u8).collect()
}

fn items() -> Vec<Item> {
    let many = |from: usize| (from..from + 40).map(|i| File(format!("Some game with a rather long name, number {i:03}.prg").leak(), bytes(300 + i, i as u32))).collect();
    vec![
        File("config.txt", bytes(100, 1)),
        Folder("Games", vec![
            File("not in a system.prg", bytes(10, 1)),
            Folder("NES", vec![File("other.prg", bytes(10, 1))]),
            Folder("C64", vec![
                File("Müde_Bären (Disk 2 of 2).d64", bytes(174_848, 2)),
                File("Müde_Bären (Disk 1 of 2).d64", bytes(174_848, 3)),
                File("._Hidden.prg", bytes(50, 1)),
                File("Empty.prg", vec![]),
                File("readme.txt", bytes(50, 1)),
                // Exactly 13 and 26 letters, which end without a zero
                File("thirteen1.prg", bytes(512, 4)),
                File("twenty-six letters abc.crt", bytes(70_000, 5)),
                Short(b"BLOCKS  PRG", 0x18, 0x20, bytes(1000, 6)),
                Short(b"LOUD    PRG", 0, 0x20, bytes(1000, 7)),
                Short(b"SECRET  PRG", 0, 0x22, bytes(1000, 7)),
                Folder("A folder of many", many(0)),
                Folder("B", vec![Folder("deeper", many(100)), Folder("empty", vec![])]),
            ]),
        ]),
        Folder("roms", vec![Folder("c64", vec![File("Kernal.rom", bytes(8192, 8)), File("README.txt", bytes(80, 1)), Short(b"BASIC      ", 0, 0x20, bytes(8192, 9))])]),
    ]
}

fn library() -> Box<Library> {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| Box::new(Library::new())).unwrap().join().unwrap()
}

/// Returns the steps it took.
fn read(library: &mut Library, files: &mut Files<Card>) -> usize {
    library.read();
    let mut steps = 0;
    while library.state() == State::Reading {
        steps += 1;
        assert!(steps < 200_000, "no end");
        let _ = library.step(files);
    }
    steps
}

fn load(files: &mut Files<Card>, stored: Stored, buffer: &mut [u8]) -> Result<usize, Error<Gone>> {
    let mut load = Load::new(stored);
    while !load.step(files, buffer)? {}
    assert_eq!(load.got(), load.len());
    Ok(load.len())
}

fn titles(library: &Library) -> Vec<&str> {
    (0..library.len()).map(|i| library.get(i).unwrap().title).collect()
}

fn id(library: &Library, title: &str) -> GameId {
    (0..library.len()).map(|i| library.get(i).unwrap()).find(|g| g.title == title).unwrap_or_else(|| panic!("no {title}")).id
}

#[test]
fn whole_cards() {
    let (mut l, mut buffer) = (library(), vec![0; 200_000]);
    for (fat32, per_cluster) in [(true, 1), (true, 8), (true, 128), (false, 1), (false, 4)] {
        let card = Maker::card(fat32, per_cluster, items());
        let reads = card.reads.clone();
        let mut files = Files::new(card).unwrap();
        let steps = read(&mut l, &mut files);
        println!("{} files, {steps} steps, {} blocks", l.len(), reads.get());
        assert_eq!((l.state(), l.damaged(), l.is_full(), l.len()), (State::Ready, 0, false, 85));
        let all = titles(&l);
        assert_eq!((all[0], all[1], all[2]), ("blocks", "LOUD", "Muede Baeren"));
        assert!(all.contains(&"twenty-six letters abc") && all.contains(&"thirteen1") && all[3..].contains(&"Some game with a rather long name, number 139"));
        let bears = l.game(id(&l, "Muede Baeren")).unwrap();
        assert_eq!((bears.disks, bears.system, bears.folder), (2, System::C64, ""));
        for (disk, seed) in l.disks(bears.id).zip([3, 2]) {
            assert_eq!(load(&mut files, disk.stored, &mut buffer), Ok(174_848));
            assert!(buffer[..174_848] == bytes(174_848, seed));
        }
        for (title, len, seed) in [("thirteen1", 512, 4), ("twenty-six letters abc", 70_000, 5), ("blocks", 1000, 6), ("Some game with a rather long name, number 007", 307, 7)] {
            let disk = l.disks(id(&l, title)).next().unwrap();
            assert_eq!(load(&mut files, disk.stored, &mut buffer), Ok(len), "{title}");
            assert!(buffer[..len] == bytes(len, seed), "{title}");
        }
        assert_eq!(l.game(id(&l, "Some game with a rather long name, number 120")).unwrap().folder, "deeper");
        assert_eq!(l.roms().count(), 2);
        for (name, seed) in [("kernal", 8), ("KERNAL.ROM", 8), ("basic", 9)] {
            assert_eq!(load(&mut files, l.rom(System::C64, name).unwrap().stored, &mut buffer), Ok(8192));
            assert!(buffer[..8192] == bytes(8192, seed));
        }
        assert!(l.rom(System::C64, "chargen").is_none());
        let large = l.disks(bears.id).next().unwrap().stored;
        assert_eq!(load(&mut files, large, &mut buffer[..1000]), Err(Error::TooLarge));
    }
}

#[test]
fn a_game_loads_while_the_list_is_read() {
    let (mut l, mut files) = (library(), Files::new(Maker::card(true, 1, items())).unwrap());
    read(&mut l, &mut files);
    let stored = l.disks(id(&l, "Muede Baeren")).next().unwrap().stored;
    let all = titles(&l).join("\n");
    let (mut loading, mut buffer) = (Load::new(stored), vec![0; stored.size as usize]);
    l.read();
    while l.state() == State::Reading || loading.got() < loading.len() {
        l.step(&mut files).unwrap();
        loading.step(&mut files, &mut buffer).unwrap();
    }
    assert!(buffer == bytes(174_848, 3));
    assert_eq!(titles(&l).join("\n"), all);
}

#[test]
fn two_load_at_the_same_time() {
    let (mut l, mut files) = (library(), Files::new(Maker::card(true, 1, items())).unwrap());
    read(&mut l, &mut files);
    let stored = l.disks(id(&l, "Muede Baeren")).next().unwrap().stored;
    let other = l.roms().next().unwrap().stored;
    let (mut one, mut two) = (Load::new(stored), Load::new(other));
    let (mut a, mut b) = (vec![0; stored.size as usize], vec![0; other.size as usize]);
    let (mut first, mut second) = (false, false);
    while !first || !second {
        first |= one.step(&mut files, &mut a).unwrap();
        second |= two.step(&mut files, &mut b).unwrap();
    }
    assert!(a == bytes(174_848, 3));
}

/// Every write to the card makes a new `Files`.
#[test]
fn a_game_loads_while_others_write() {
    let (mut l, mut files) = (library(), Files::new(Maker::card(true, 1, items())).unwrap());
    read(&mut l, &mut files);
    let stored = l.disks(id(&l, "Muede Baeren")).next().unwrap().stored;
    let (mut loading, mut buffer, mut steps) = (Load::new(stored), vec![0; stored.size as usize], 0);
    while !loading.step(&mut files, &mut buffer).unwrap() {
        steps += 1;
        if steps % 7 == 0 {
            files = Files::new(Maker::card(true, 1, items())).unwrap();
        }
    }
    assert!(buffer == bytes(174_848, 3) && steps < 400);
}

/// Something else changes after every single block: it takes as many steps as without that, and hardly more is read.
#[test]
fn what_others_write_costs_no_way() {
    let card = Maker::card(true, 1, vec![Folder("games", vec![Folder("amiga", vec![File("large.adf", bytes(901_120, 5))])])]);
    let reads = card.reads.clone();
    let (mut l, mut files) = (library(), Files::new(card).unwrap());
    read(&mut l, &mut files);
    let stored = l.disks(id(&l, "large")).next().unwrap().stored;
    let (mut loading, mut buffer, mut steps) = (Load::new(stored), vec![0; stored.size as usize], 1);
    reads.set(0);
    while !loading.step(&mut files, &mut buffer).unwrap() {
        files.others_wrote();
        steps += 1;
    }
    assert!(buffer == bytes(901_120, 5));
    // The block, and that of the table with the way to it.
    let blocks = 901_120 / 512;
    assert!(steps == blocks && reads.get() <= 2 * blocks + 10, "{steps} steps, {} blocks", reads.get());

    // Whoever loses the place finds it again.
    let mut loading = Load::new(stored);
    buffer.fill(0);
    for n in 0.. {
        if n % 500 == 7 {
            files.lose_place();
        }
        if loading.step(&mut files, &mut buffer).unwrap() {
            break;
        }
    }
    assert!(buffer == bytes(901_120, 5));
}

/// With clusters of one block the way to where it was is long.
#[test]
fn a_large_one_loads_while_others_write() {
    let card = || Maker::card(true, 1, vec![Folder("games", vec![Folder("amiga", vec![File("large.adf", bytes(901_120, 5))])])]);
    let (mut l, mut files) = (library(), Files::new(card()).unwrap());
    read(&mut l, &mut files);
    let stored = l.disks(id(&l, "large")).next().unwrap().stored;
    let (mut loading, mut buffer, mut steps) = (Load::new(stored), vec![0; stored.size as usize], 0);
    while !loading.step(&mut files, &mut buffer).unwrap() {
        steps += 1;
        if steps % 300 == 0 {
            files = Files::new(card()).unwrap();
        }
    }
    assert!(buffer == bytes(901_120, 5));
}

#[test]
fn nothing_there() {
    let mut l = library();
    for items in [vec![], vec![Folder("games", vec![])], vec![File("games", bytes(10, 1))]] {
        let mut files = Files::new(Maker::card(true, 1, items)).unwrap();
        read(&mut l, &mut files);
        assert_eq!((l.state(), l.len(), l.damaged()), (State::Ready, 0, 0));
    }
    assert_eq!(Files::new(Card::default()).err(), Some(Error::Damaged));
}

#[test]
fn a_card_that_goes_away() {
    let mut l = library();
    for until in 0..69 {
        let mut card = Maker::card(true, 1, items());
        card.until = Some(until);
        match Files::new(card) {
            Err(e) => assert_eq!(e, Error::Card(Gone)),
            Ok(mut files) => {
                read(&mut l, &mut files);
                assert_eq!((l.state(), l.len()), (State::Failed, 0));
            }
        }
    }
}

#[test]
fn a_folder_without_an_end() {
    let mut l = library();
    for fat32 in [true, false] {
        for length in 1..12 {
            // The clusters of "A folder of many" in a circle.
            let mut card = Maker::card(fat32, 1, vec![Folder("games", vec![Folder("c64", (0..60).map(|i| File(format!("The game number {i}.prg").leak(), bytes(5, i))).collect())])]);
            let mut files = Files::new(card.clone()).unwrap();
            read(&mut l, &mut files);
            assert_eq!((l.len(), l.damaged()), (60, 0));
            // Folders are written after what is in them: files took 3, 5 ... 121, then c64 begins at 123.
            let (first, size) = (123, if fat32 { 4 } else { 2 });
            let last = first + 2 * (length - 1);
            let (i, at) = (PARTITION + 32 + last * size / 512, (last * size % 512) as usize);
            let mut block = **card.blocks.get(&i).unwrap();
            block[at..at + 2].copy_from_slice(&(first as u16).to_le_bytes());
            card.blocks.insert(i, Arc::new(block));
            let mut files = Files::new(card).unwrap();
            let steps = read(&mut l, &mut files);
            assert_eq!((l.state(), l.damaged()), (State::Ready, 1), "{length}");
            assert!(steps < 60 && l.len() < 60, "{steps} steps, {} games", l.len());
        }
    }
}

/// Wrong bytes anywhere: whatever comes out, it comes without a panic and soon.
#[test]
fn damaged_cards() {
    let (mut l, mut buffer, mut seed) = (library(), vec![0; 200_000], 1u32);
    let mut random = move |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 7) as usize % n
    };
    let (mut most, mut refused, mut damaged) = (0, 0, 0);
    for (fat32, per_cluster) in [(true, 1), (true, 4), (false, 1)] {
        let good = Maker::card(fat32, per_cluster, items());
        // The first ones say how the rest is laid out, and names are more telling than what is in files.
        let blocks: Vec<u32> = good.blocks.iter().filter(|(_, b)| b[11] == 0x0F || b[43] == 0x0F).map(|(i, _)| *i).collect();
        let head: Vec<u32> = good.blocks.keys().copied().take(24).collect();
        for round in 0..1500 {
            let mut card = good.clone();
            for _ in 0..1 + round % 12 {
                let from = if random(2) == 0 { &blocks } else { &head };
                let i = from[random(from.len())];
                let mut block = **card.blocks.get(&i).unwrap();
                match random(4) {
                    0 => block.fill(random(256) as u8),
                    1 => (0..20).for_each(|_| block[random(512)] = random(256) as u8),
                    // Numbers of clusters and the like
                    2 => (0..4).for_each(|_| { let at = random(128) * 4; block[at..at + 4].copy_from_slice(&(random(200) as u32).to_le_bytes()) }),
                    _ => block[random(62)] = random(256) as u8,
                }
                // Else it ends at once.
                if i <= PARTITION {
                    block[510..].copy_from_slice(&[0x55, 0xAA]);
                }
                card.blocks.insert(i, Arc::new(block));
            }
            let reads = card.reads.clone();
            let Ok(mut files) = Files::new(card) else {
                refused += 1;
                continue;
            };
            read(&mut l, &mut files);
            assert_ne!(l.state(), State::Reading);
            damaged += (l.damaged() > 0) as usize;
            for i in (0..l.len()).step_by(7) {
                let game = l.get(i).unwrap();
                assert_eq!(l.place(game.id), Some(i));
                for disk in l.disks(game.id) {
                    let _ = load(&mut files, disk.stored, &mut buffer);
                }
            }
            most = most.max(reads.get());
        }
    }
    println!("{refused} refused, {damaged} with damaged folders, at most {most} blocks read");
    assert!(refused > 100 && damaged > 100);
}
