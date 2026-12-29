use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx, Mode, TimeSource, Timestamp, VolumeIdx, VolumeManager};
use luneo_beam_saves::*;
use std::{cell::RefCell, collections::BTreeMap, convert::Infallible, rc::Rc};

const PARTITION: u32 = 2048;
const FOLDERS: [&str; 2] = ["SAVES", "C64"];

/// Blocks that aren't there are zero. Counts what is written.
#[derive(Clone, Default)]
struct Card(Rc<RefCell<BTreeMap<u32, [u8; 512]>>>, Rc<RefCell<Vec<u32>>>);

impl BlockDevice for Card {
    type Error = Infallible;
    fn read(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), Infallible> {
        for (block, i) in blocks.iter_mut().zip(start.0..) {
            block.contents = self.0.borrow().get(&i).copied().unwrap_or([0; 512]);
        }
        Ok(())
    }
    fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), Infallible> {
        for (block, i) in blocks.iter().zip(start.0..) {
            self.0.borrow_mut().insert(i, block.contents);
            self.1.borrow_mut().push(i);
        }
        Ok(())
    }
    fn num_blocks(&self) -> Result<BlockCount, Infallible> {
        Ok(BlockCount(1 << 24))
    }
}

struct NoTime;
impl TimeSource for NoTime {
    fn get_timestamp(&self) -> Timestamp {
        Timestamp { year_since_1970: 56, zero_indexed_month: 0, zero_indexed_day: 0, hours: 0, minutes: 0, seconds: 0 }
    }
}

/// As on a small partition.
const PER_CLUSTER: u32 = 1;

/// An empty FAT32.
fn card() -> Card {
    let (reserved, fat, clusters) = (32, 600, 70_000);
    let total = reserved + 2 * fat + clusters * PER_CLUSTER;
    let card = Card::default();
    let put = |i, parts: &[(usize, &[u8])]| {
        let mut b = [0; 512];
        parts.iter().for_each(|(at, data)| b[*at..at + data.len()].copy_from_slice(data));
        b[510..].copy_from_slice(&[0x55, 0xAA]);
        card.0.borrow_mut().insert(i, b);
    };
    put(0, &[(450, &[0x0C]), (454, &PARTITION.to_le_bytes()), (458, &total.to_le_bytes())]);
    put(PARTITION, &[
        (11, &512u16.to_le_bytes()), (13, &[PER_CLUSTER as u8]), (14, &(reserved as u16).to_le_bytes()), (16, &[2]), (32, &total.to_le_bytes()),
        (36, &fat.to_le_bytes()), (44, &[2]), (48, &[1]),
    ]);
    put(PARTITION + 1, &[(0, b"RRaA"), (484, b"rrAa"), (488, &[0xFF; 8])]);
    for table in [PARTITION + reserved, PARTITION + reserved + fat] {
        let mut b = [0; 512];
        [0x0FFF_FFF8u32, 0x0FFF_FFFF, 0x0FFF_FFFF].iter().enumerate().for_each(|(i, v)| b[i * 4..][..4].copy_from_slice(&v.to_le_bytes()));
        card.0.borrow_mut().insert(table, b);
    }
    card
}

/// As the kernel does it, past the file system.
fn write(card: &Card, room: &Room, data: &[u8]) {
    let mut at = 0;
    while at < data.len() / BLOCK {
        let run = room.at(at).expect("room");
        for i in 0..(run.count as usize).min(data.len() / BLOCK - at) {
            card.0.borrow_mut().insert(run.start + i as u32, data[(at + i) * BLOCK..][..BLOCK].try_into().unwrap());
        }
        at += run.count as usize;
    }
}

fn read(card: &Card, name: &str) -> Vec<u8> {
    let manager = VolumeManager::new(card.clone(), NoTime);
    let volume = manager.open_volume(VolumeIdx(0)).unwrap();
    let mut folder = volume.open_root_dir().unwrap();
    FOLDERS.iter().for_each(|f| folder.change_dir(*f).unwrap());
    let file = folder.open_file_in_dir(name, Mode::ReadOnly).unwrap();
    let mut data = vec![0; file.length() as usize];
    let mut got = 0;
    while got < data.len() {
        got += file.read(&mut data[got..]).unwrap();
    }
    data
}

fn a_head(state: usize) -> Head {
    Head { game: 0x1234_5678_9ABC_DEF0, number: 7, time: 1_798_471_502, title: "Müllers Mühle".into(), state }
}

fn a_file(len: usize) -> (Vec<u8>, Vec<u8>) {
    let state: Vec<u8> = (0..len as u64).map(|i| (i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56) as u8 ^ (i * i / 7) as u8).collect();
    let picture: Vec<u32> = (0..384 * 272).map(|i| if i % 384 < 192 { 0xFF_0000 } else { 0x00_80FF }).collect();
    (pack(&a_head(len), &picture, 384, &state), state)
}

#[test]
fn a_state_comes_back() {
    for len in [0, 1, 511, 512, 100_000] {
        let (mut file, state) = a_file(len);
        assert_eq!(file.len(), a_head(len).blocks() * BLOCK);
        assert_eq!(head(&file[..BLOCK]), Some(a_head(len)));
        // What is left of a longer one doesn't count.
        file.extend([9; 1000]);
        assert_eq!(unpack(&file), Some((a_head(len), state.as_slice().into())));
        let small = thumb(&file[..HEAD * BLOCK]).unwrap();
        assert_eq!((small[0], small[95], small[96 * 67], small[96 * 68 - 1]), (0xFF_0000, 0x00_82FF, 0xFF_0000, 0x00_82FF));
    }
}

#[test]
fn what_packs_well_is_packed() {
    let state: Vec<u8> = (0..1 << 20).map(|i: u32| if i % 4096 < 600 { (i.wrapping_mul(0x9E37_79B1) >> 24) as u8 } else { 0 }).collect();
    let file = pack(&a_head(0), &[], 384, &state);
    assert!(file.len() < 300_000 && file.starts_with(b"LBSAVE2") && a_file(5000).0.starts_with(b"LBSAVE1"), "{}", file.len());
    let known = head(&file).unwrap();
    assert_eq!(known.blocks() * BLOCK, file.len());
    assert_eq!(unpack(&file), Some((known, state.into())));
    let mut bad = file.clone();
    bad[HEAD * BLOCK + 1000] ^= 1;
    assert!(unpack(&bad).is_none());
}

/// Written by the version before there were packed ones: 40 bytes of numbers, no title.
#[test]
fn files_from_before_are_read() {
    let mut old = a_file(5000).0;
    // It had zeros where the size of a packed one is now.
    assert_eq!(old[52..56], [0; 4]);
    old.truncate(HEAD * BLOCK + 5000);
    assert_eq!(unpack(&old).unwrap().1.len(), 5000);
}

#[test]
fn damage_is_found() {
    let (file, _) = a_file(5000);
    for at in [0, 20, 60, 300, 505] {
        let mut bad = file.clone();
        bad[at] ^= 4;
        assert!(head(&bad).is_none() && thumb(&bad).is_none() && unpack(&bad).is_none(), "{at}");
    }
    let mut bad = file.clone();
    bad[HEAD * BLOCK + 4999] ^= 1;
    assert!(unpack(&bad).is_none() && thumb(&bad).is_some());
    bad[BLOCK + 5] ^= 1;
    assert!(thumb(&bad).is_none() && head(&bad).is_some());
    for len in [0, 100, BLOCK, HEAD * BLOCK, file.len() - BLOCK] {
        assert!(unpack(&file[..len]).is_none());
    }
}

#[test]
fn long_titles_are_cut_between_letters() {
    let long = Head { title: "ü".repeat(100), ..a_head(0) };
    assert_eq!(head(&pack(&Head { title: format!("x{}", long.title), ..long.clone() }, &[], 384, &[])).unwrap().title, format!("x{}", "ü".repeat(63)));
    assert_eq!(head(&pack(&long, &[], 384, &[])).unwrap().title, "ü".repeat(64));
}

#[test]
fn a_file_gets_room_once() {
    let card = card();
    let (file, state) = a_file(60_000);
    let name = Slot::Auto(0).file_name(5);
    let blocks = file.len() / BLOCK;
    let room = reserve(card.clone(), NoTime, &FOLDERS, &name, blocks + 10).unwrap();
    assert_eq!(room.blocks(), blocks + 10);
    // Folders, tables, entries, but no contents.
    let written = card.1.take();
    assert!(written.iter().all(|b| room.0.iter().all(|r| !(r.start..r.start + r.count).contains(b))));
    assert!(written.len() < 40, "{}", written.len());
    // The tables before the file's entry.
    let tables = PARTITION + 32..PARTITION + 32 + 1200;
    let end = &written[written.iter().rposition(|b| tables.contains(b)).unwrap()..];
    assert!(end.len() > 1, "{written:?}");
    write(&card, &room, &file);
    let back = read(&card, &name);
    assert_eq!((back.len(), unpack(&back).unwrap().1), ((blocks + 10) * BLOCK, state.as_slice().into()));

    // Whoever only reads writes, too: embedded-sdmmc does so when it closes a volume.
    card.1.take();
    // Again, and with less: the same place, and nothing is written.
    assert_eq!(reserve(card.clone(), NoTime, &FOLDERS, &name, blocks + 10).unwrap(), room);
    assert_eq!(reserve(card.clone(), NoTime, &FOLDERS, &name, 20).unwrap().blocks(), 20);
    assert_eq!(card.1.take(), []);

    // Another file is somewhere else, and in between the first one has to grow around it.
    let other = Slot::Own(1).file_name(5);
    let second = reserve(card.clone(), NoTime, &FOLDERS, &other, 30).unwrap();
    let larger = reserve(card.clone(), NoTime, &FOLDERS, &name, 300).unwrap();
    let all = |r: &Room| r.0.iter().flat_map(|r| r.start..r.start + r.count).collect::<Vec<_>>();
    assert_eq!((all(&larger).len(), &all(&larger)[..room.blocks()]), (300, &all(&room)[..]));
    assert!(larger.0.len() > 1 && all(&larger).iter().all(|b| !all(&second).contains(b)));
    assert_eq!(unpack(&read(&card, &name)).unwrap().1, state);
    let (large, state) = a_file(100_000);
    write(&card, &larger, &large);
    write(&card, &second, &[7; 30 * BLOCK]);
    assert_eq!(unpack(&read(&card, &name)).unwrap().1, state);
    assert_eq!(read(&card, &other), [7; 30 * BLOCK]);
}

#[test]
fn places_in_a_room() {
    let room = Room(vec![Run { start: 100, count: 3 }, Run { start: 50, count: 2 }]);
    assert_eq!([0, 2, 3, 4].map(|i| room.at(i).unwrap()), [(100, 3), (102, 1), (50, 2), (51, 1)].map(|(start, count)| Run { start, count }));
    assert_eq!(room.at(5), None);
}

#[test]
fn names() {
    assert_eq!(Slot::all().count(), 10);
    assert_eq!(Slot::Auto(1).file_name(0x0000_0001_0000_00F0), "000000F1.A1");
    assert_eq!(Slot::Own(8).file_name(0x12), "00000012.S8");
}

/// The date costs nothing: a file gets it with its entry, and the entry is only written when the file is made or gets larger.
#[test]
fn a_file_has_the_date_of_its_room() {
    struct At(u8);
    impl TimeSource for At {
        fn get_timestamp(&self) -> Timestamp {
            Timestamp::from_calendar(2026, 12, self.0, 10, 20, 30).unwrap()
        }
    }
    let date = |card: &Card, name: &str| {
        let manager = VolumeManager::new(card.clone(), NoTime);
        let volume = manager.open_volume(VolumeIdx(0)).unwrap();
        let mut dir = volume.open_root_dir().unwrap();
        FOLDERS.iter().for_each(|f| dir.change_dir(*f).unwrap());
        dir.find_directory_entry(name).unwrap().mtime.to_string()
    };
    let (dated, plain) = (card(), card());
    let name = Slot::Auto(0).file_name(5);
    for (day, blocks, shown) in [(28, 30, 28), (29, 30, 28), (29, 20, 28), (30, 90, 30)] {
        dated.1.take();
        plain.1.take();
        let rooms = (reserve(dated.clone(), At(day), &FOLDERS, &name, blocks).unwrap(), reserve(plain.clone(), NoTime, &FOLDERS, &name, blocks).unwrap());
        assert_eq!((rooms.0, dated.1.take()), (rooms.1, plain.1.take()));
        assert_eq!(date(&dated, &name), format!("2026-12-{shown} 10:20:30"));
    }
}
