//! The Macintosh with a ROM of our own, its hard disk and its CDs on a card that answers sooner or later: what it does is the same. And with the
//! ROM and the systems of a real one, if they are in the folder for private files.

use std::fs::File;
use std::os::unix::fs::FileExt;
use std::task::Poll;

use luneo_beam_emu::answer::MOST_STATE;
use luneo_beam_emu::{Core, Emulator, Error, Game, Input, JOURNAL, Mouse, Progress, Roms, System, Told, Wish};
use luneo_beam_emu_check::mac::{COUNTER, FROM_CDS, FROM_DISK, cd, disk, rom};

const SECTOR: usize = 512;
const NAME: &str = "System.img";
const CDS: [&str; 2] = ["A game.iso", "B.TOAST"];
/// The values of its options, by their places.
const FROM_CD: [usize; 3] = [0, 2, 1];
const FROM_ITS_DISK: [usize; 3] = [0, 2, 0];

#[derive(Clone)]
struct Card {
    files: Vec<(&'static str, Vec<u8>)>,
    notes: String,
    /// Pictures until an answer.
    late: u32,
    wish: Option<(u32, Wish)>,
}

impl Card {
    fn new(late: u32, is_formatted: bool) -> Self {
        Self { files: vec![(NAME, disk(is_formatted)), (CDS[0], cd(1)), (CDS[1], cd(2)), (JOURNAL, vec![0; 8 << 20])], notes: String::new(), late, wish: None }
    }

    fn file(&mut self, name: &str) -> Option<&mut Vec<u8>> {
        self.files.iter_mut().find(|(n, _)| *n == name).map(|(_, data)| data)
    }

    fn step(&mut self, e: &mut Emulator) {
        if self.wish.is_none() {
            self.wish = e.wants().map(|wish| (self.late, wish));
        }
        match self.wish.take() {
            Some((0, wish)) => {
                let answer = self.answer(wish);
                e.told(&answer);
            }
            Some((left, wish)) => self.wish = Some((left - 1, wish)),
            None => {}
        }
    }

    fn answer(&mut self, wish: Wish) -> Told {
        match wish {
            Wish::Names => Told::Names(self.files.iter().filter(|(n, _)| *n != JOURNAL).map(|(n, data)| (n.to_string(), data.len() as u64)).collect()),
            Wish::Journal => Told::Journal { size: 8 << 20, whose: 1, seed: 1, note: String::new() },
            Wish::Read { file, from, len } => self.file(&file).map_or(Told::Failed("no such file".into()), |f| Told::Read(f[from as usize..f.len().min(from as usize + len)].to_vec())),
            Wish::Write { file, from, data } => {
                self.file(&file).expect("it is there")[from as usize..][..data.len()].copy_from_slice(&data);
                Told::Written
            }
            Wish::Time => Told::Time { now: 1_000_000_000, zone: 3600 },
            Wish::Notes => Told::Notes(self.notes.clone()),
            Wish::Note(text) => {
                self.notes = text;
                Told::Written
            }
            other => panic!("a Macintosh doesn't ask for {other:?}"),
        }
    }
}

fn load(name: &str, options: &[usize], rom: &[u8]) -> Result<Emulator, Error> {
    let known = |system| (system == System::Mac).then_some(Core::MAC);
    let mut roms = Roms::default();
    assert!(roms.add("quadra800.rom", rom));
    Emulator::load_known(known, System::Mac, &Game { name, disks: &[], first: 0, options }, &roms, 48_000, None)
}

fn run(e: &mut Emulator, card: &mut Card, pictures: usize) {
    for _ in 0..pictures {
        card.step(e);
        let mut sound = Vec::new();
        e.run_frame(&Input::default(), &mut sound);
        assert!((800..=802).contains(&sound.len()), "{}", sound.len());
    }
}

fn memory(e: &mut Emulator, at: usize, len: usize) -> Vec<u8> {
    let mut bytes = vec![0; len];
    while e.inside().read("memory", at as u64, &mut bytes) != std::task::Poll::Ready(Ok(len)) {}
    bytes
}

fn counter(e: &mut Emulator) -> u32 {
    u32::from_be_bytes(memory(e, COUNTER, 4).try_into().unwrap())
}

fn until(e: &mut Emulator, card: &mut Card, what: &str, is: impl Fn(&mut Emulator) -> bool) {
    for _ in 0..2000 {
        if is(e) {
            return;
        }
        run(e, card, 1);
    }
    panic!("{what} never came: {:?}", e.progress());
}

fn all_is_done(e: &mut Emulator, card: &Card) {
    assert_eq!(memory(e, FROM_DISK, SECTOR), disk(false)[2 * SECTOR..3 * SECTOR].iter().map(|b| !b).collect::<Vec<u8>>());
    assert_eq!(FROM_CDS.map(|at| memory(e, at, 2048)), [1, 2].map(|n| cd(n)[..2048].to_vec()));
    assert_eq!(card.files[0].1[3 * SECTOR..4 * SECTOR], memory(e, FROM_DISK, SECTOR));
    assert!(card.files[0].1[..3 * SECTOR] == disk(false)[..3 * SECTOR] || card.files[0].1.starts_with(b"ER"));
}

#[test]
fn reads_and_writes_its_disks() {
    // With a system on the disk the CDs come when that is up; without one the first is there from the start.
    for (late, is_formatted, options) in [(0, true, FROM_ITS_DISK), (3, true, FROM_ITS_DISK), (7, false, FROM_ITS_DISK), (1, true, FROM_CD)] {
        let mut card = Card::new(late, is_formatted);
        let mut e = load(NAME, &options, &rom()).unwrap();
        assert_eq!(*e.progress(), Progress::Starting);
        until(&mut e, &mut card, "the end", |e| counter(e) > 0);
        assert_eq!(*e.progress(), Progress::Running);
        run(&mut e, &mut card, 60);
        all_is_done(&mut e, &card);
        assert_eq!((e.video().width, e.video().height, e.screen()), (720, 480, Some("480i60")));
        let mut lines = [[0; 720]; 2];
        lines.iter_mut().zip([2, 3]).for_each(|(line, y)| e.line(y, line));
        assert_eq!([39, 40, 43, 44, 679, 680].map(|x| lines[0][x]), [0, 0xFF_FFFF, 0xFF_FFFF, 0xFF, 0xFF, 0]);
        assert_eq!(lines[1][40], 0xFF);
        let mut whole = vec![1; 720 * 480];
        e.whole(&mut whole, &luneo_beam_emu::Alone);
        assert!(whole[2 * 720..3 * 720] == lines[0] && whole[3 * 720..4 * 720] == lines[1]);
    }
}

#[test]
fn goes_on_from_a_state() {
    let mut card = Card::new(2, true);
    let mut e = load(NAME, &FROM_ITS_DISK, &rom()).unwrap();
    // At all times on its way, while a drive waits, and at the end. One from before the card has said what is there is of no use.
    let mut states = vec![];
    run(&mut e, &mut card, 30);
    for _ in 0..16 {
        states.push((e.save_state(), card.clone()));
        run(&mut e, &mut card, 7);
    }
    let done = counter(&mut e);
    assert!(done > 0);
    for (i, (state, then)) in states.into_iter().enumerate() {
        // In this one, which has written to the disk since, and in a new one with the disk as it was then.
        for (mut card, mut e) in [(card.clone(), e.clone()), (then, load(NAME, &FROM_ITS_DISK, &rom()).unwrap())] {
            card.wish = None;
            e.load_state(&state).unwrap_or_else(|why| panic!("{i}: {why}"));
            assert!(e.save_state() == state, "{i}");
            let before = counter(&mut e);
            until(&mut e, &mut card, "the end", |e| counter(e) > before);
            run(&mut e, &mut card, 60);
            all_is_done(&mut e, &card);
        }
    }
    // Another speed or another picture is no other machine; another amount of memory only as long as nothing runs.
    let state = e.save_state();
    let mut other = load(NAME, &[1, 0, 1, 1], &rom()).unwrap();
    other.load_state(&state).unwrap();
    assert_eq!(counter(&mut other), counter(&mut e));
    let mut large = load(NAME, &[1, 2, 0], &rom()).unwrap();
    run(&mut large, &mut Card::new(0, true), 30);
    let before = large.save_state();
    assert_eq!(large.load_state(&state), Err(Error::Game("this state is of a Macintosh with 16 MB".into())));
    assert!(large.save_state() == before);
    for damaged in [&state[..state.len() - 1], &state[..40], b"LBM1", b""] {
        assert!(e.load_state(damaged).is_err());
    }
    assert!(e.save_state() == state);
}

/// Of 64 MB that are full there is no state: neither the machine nor the kernel has room for one. It says so, and nothing else happens to it.
#[test]
fn a_full_memory() {
    for (option, megabytes, fits) in [(1, 32, true), (2, 64, false)] {
        let mut e = load(NAME, &[option, 2, 0], &rom()).unwrap();
        run(&mut e, &mut Card::new(0, true), 30);
        let piece: Vec<u8> = (0..1 << 20).map(|i: u32| (i.wrapping_mul(0x9E37_79B1) >> 24) as u8 | 1).collect();
        for n in 1..megabytes {
            assert!(matches!(e.inside().write("memory", n << 20, &piece), Poll::Ready(Ok(()))));
        }
        let state = e.save_state();
        assert_eq!(!state.is_empty(), fits);
        assert!(!fits || state.len() > (megabytes as usize - 1) << 20 && state.len() <= MOST_STATE);
        let mut out = b"before".to_vec();
        e.add_state(&mut out);
        assert!(out.starts_with(b"before") && (out.len() > 6) == fits);
        if fits {
            e.load_state(&state).unwrap();
            assert!(e.save_state() == state);
        } else {
            assert!(e.load_state(&state).is_err());
        }
        run(&mut e, &mut Card::new(0, true), 5);
    }
}

#[test]
fn a_cd_that_is_gone_is_taken_out() {
    let mut card = Card::new(0, true);
    let mut e = load(NAME, &FROM_ITS_DISK, &rom()).unwrap();
    until(&mut e, &mut card, "the end", |e| counter(e) > 0);
    let state = e.save_state();
    card.files.retain(|(n, _)| *n != CDS[0]);
    e.load_state(&state).unwrap();
    run(&mut e, &mut card, 5);
    assert_eq!(e.disk(0), None);
    assert_eq!(*e.progress(), Progress::Running);
}

/// Whoever copies a game's CD beside the disk later goes on from a state as well.
#[test]
fn a_cd_that_is_new_is_put_in() {
    let mut card = Card::new(1, true);
    let cds = card.files.split_off(1);
    card.files.push(cds[2].clone());
    let mut e = load(NAME, &FROM_ITS_DISK, &rom()).unwrap();
    run(&mut e, &mut card, 60);
    assert_eq!(counter(&mut e), 0);
    for cd in &cds[..2] {
        let state = e.save_state();
        card.files.push(cd.clone());
        card.wish = None;
        e.load_state(&state).unwrap();
        run(&mut e, &mut card, 60);
    }
    assert!(counter(&mut e) > 0);
    all_is_done(&mut e, &card);
}

#[test]
fn starts_from_a_cd_alone() {
    let mut card = Card::new(1, true);
    // As it is with a system on it: the first block, and one driver.
    let first = card.file(CDS[1]).unwrap();
    (first[0], first[1], first[17]) = (b'E', b'R', 1);
    let mut e = load(CDS[1], &[], &rom()).unwrap();
    run(&mut e, &mut card, 60);
    assert!(!matches!(e.progress(), Progress::Failed(_)), "{:?}", e.progress());
    // No hard disk there: its ROM waits for that forever.
    assert_eq!(counter(&mut e), 0);
    let state = e.save_state();
    let mut other = load(CDS[1], &[], &rom()).unwrap();
    other.load_state(&state).unwrap();
    assert!(other.save_state() == state);
    card.files.retain(|(n, _)| *n != CDS[1]);
    let mut e = load(CDS[1], &[], &rom()).unwrap();
    run(&mut e, &mut card, 5);
    assert_eq!(*e.progress(), Progress::Failed("B.TOAST is gone".into()));
}

/// The CD of a game: its ROM would show a question mark for ever.
#[test]
fn a_cd_without_a_system_says_what_to_start() {
    for (has_disk, late, want) in [(true, 0, "Start System.img: the CD is on its desktop then"), (false, 2, "Put the image of a hard disk with one beside it, and start that")] {
        let mut card = Card::new(late, true);
        card.file(CDS[1]).unwrap()[..18].copy_from_slice(b"ER\x02\0\0\x14\x4f\xff\0\0\0\0\0\0\0\0\0\0");
        card.files.retain(|(n, _)| has_disk || *n != NAME);
        let mut e = load(CDS[1], &[], &rom()).unwrap();
        run(&mut e, &mut card, 30);
        assert_eq!(*e.progress(), Progress::Failed(format!("There is no system on B.TOAST. {want}")));
    }
}

#[test]
fn says_what_is_wrong() {
    let mut damaged = rom();
    damaged[5000] ^= 1;
    assert_eq!(load(NAME, &[], &damaged).err(), Some(Error::Game("the ROM is damaged".into())));
    for (at, mark, why) in [(1024, &b"BD"[..], "System.img is a single volume, not the image of a whole hard disk"), (510, &[0x55, 0xAA], "System.img is the hard disk of a PC")] {
        let mut card = Card::new(0, false);
        card.files[0].1[at..at + 2].copy_from_slice(mark);
        let mut e = load(NAME, &[], &rom()).unwrap();
        run(&mut e, &mut card, 20);
        assert_eq!(*e.progress(), Progress::Failed(why.into()));
    }
}

fn private(name: &str) -> Option<File> {
    let path = std::env::var("HOME").ok()? + "/.local/share/luneo-beam/mac/" + name;
    let file = File::open(&path).ok();
    if file.is_none() {
        println!("skipped: no {path}");
    }
    file
}

/// System 7.5.3 from a hard disk, as on the Pi: until its Finder is there, then the mouse moves, and a state goes on.
#[test]
fn starts_a_real_system() {
    if cfg!(target_arch = "aarch64") {
        return println!("skipped: under qemu-aarch64 it takes too long");
    }
    let (Some(rom_file), Some(image)) = (private("roms/quadra800-F1ACAD13.rom"), private("quadra-7.5.3.img")) else { return };
    let mut rom = vec![0; 1 << 20];
    rom_file.read_exact_at(&mut rom, 0).unwrap();
    let mut data = vec![0; image.metadata().unwrap().len() as usize];
    image.read_exact_at(&mut data, 0).unwrap();
    let mut card = Card { files: vec![(NAME, data), (JOURNAL, vec![0; 8 << 20])], notes: String::new(), late: 1, wish: None };
    let mut e = load(NAME, &[], &rom).unwrap();
    let mut pictures = 0;
    while !memory(&mut e, 0x910, 7).starts_with(b"\x06Finder") {
        run(&mut e, &mut card, 10);
        pictures += 10;
        assert!(pictures < 100 * 60, "{:?}", e.progress());
    }
    run(&mut e, &mut card, 300);
    println!("the Finder is there after {} s", pictures / 60);
    let at = |e: &mut Emulator| memory(e, 0x82A, 2);
    let before = at(&mut e);
    let state = e.save_state();
    println!("a state has {} KB", state.len() >> 10);
    for _ in 0..3 {
        e.run_frame(&Input { mouse: Mouse { x: 20, ..Mouse::default() }, ..Input::default() }, &mut Vec::new());
        run(&mut e, &mut card, 5);
    }
    assert_ne!(at(&mut e), before);
    e.load_state(&state).unwrap();
    card.wish = None;
    run(&mut e, &mut card, 30);
    assert_eq!(at(&mut e), before);
}

/// With memory for code of its own the machine does the same, picture for picture, also with a state.
#[cfg(all(target_arch = "aarch64", target_os = "linux"))]
#[test]
fn translated_code_does_the_same() {
    use luneo_beam_emu::Zone;
    let [mut one, mut other] = [(); 2].map(|()| load(NAME, &FROM_ITS_DISK, &rom()).unwrap());
    let [mut card, mut its] = [(); 2].map(|()| Card::new(1, true));
    // As much as the kernel gives, 4 MB.
    other.translate_into(Zone::of_linux(1 << 20));
    for i in 0..300 {
        run(&mut one, &mut card, 1);
        run(&mut other, &mut its, 1);
        if i % 50 == 0 {
            assert!(one.save_state() == other.save_state(), "picture {i}");
        }
        if i == 150 {
            // Both, as they stand still then until they have read their disks again. All that was translated is gone.
            let state = one.save_state();
            for (e, card) in [(&mut one, &mut card), (&mut other, &mut its)] {
                card.wish = None;
                e.load_state(&state).unwrap();
            }
        }
    }
    assert!(counter(&mut one) > 0);
    all_is_done(&mut one, &card);
    all_is_done(&mut other, &its);
}
