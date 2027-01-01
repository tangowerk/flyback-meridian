//! The PC with its hard disk on the card: however long the card takes, the program does the same. It is that of crates/pc/tests/boot.asm:
//! a key, a sector read and written the other way round, colours, a key, mode X.

use flyback_emu::{Core, Crew, Emulator, Error, Game, Input, JOURNAL, Job, MOST, Progress, Roms, System, Told, Wish};
use flyback_emu_check::{roms, samples};

const NAME: &str = "Game.IMG";
const SECTOR: usize = 512;

#[derive(Clone)]
struct Card {
    image: Vec<u8>,
    journal: Vec<u8>,
    /// Pictures until an answer.
    late: u32,
    wish: Option<(u32, Wish)>,
}

impl Card {
    fn new(late: u32) -> Self {
        let mut image = samples(System::Pc).remove(0).1;
        image[2 * SECTOR..3 * SECTOR].iter_mut().zip(0..).for_each(|(b, i)| *b = (i * 7) as u8);
        Self { image, journal: vec![0; 8 << 20], late, wish: None }
    }

    /// The sector that was read is there the other way round.
    fn is_written(&self) -> bool {
        (0..SECTOR).all(|i| self.image[3 * SECTOR + i] == !self.image[2 * SECTOR + i])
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

    fn file(&mut self, name: &str) -> &mut Vec<u8> {
        assert!([NAME, JOURNAL].contains(&name));
        if name == NAME { &mut self.image } else { &mut self.journal }
    }

    fn answer(&mut self, wish: Wish) -> Told {
        match wish {
            Wish::Names => Told::Names(vec![(NAME.into(), self.image.len() as u64)]),
            Wish::Journal => Told::Journal { size: self.journal.len() as u64, whose: 1, seed: 1, note: String::new() },
            Wish::Read { file, from, len } => {
                assert!(len <= MOST);
                Told::Read(self.file(&file)[from as usize..][..len].to_vec())
            }
            Wish::Write { file, from, data } => {
                self.file(&file)[from as usize..][..data.len()].copy_from_slice(&data);
                Told::Written
            }
            other => panic!("a PC doesn't ask for {other:?}"),
        }
    }
}

fn start() -> Emulator {
    Emulator::load_game(System::Pc, &Game { name: NAME, disks: &[&[]], first: 0, options: &[] }, &roms(), 48_000, None).unwrap()
}

/// A key every second.
fn run(e: &mut Emulator, card: &mut Card, pictures: std::ops::Range<u32>) {
    for i in pictures {
        let mut input = Input::default();
        input.keys.set(0x04, i % 60 < 5);
        e.run_frame(&input, &mut Vec::new());
        card.step(e);
    }
}

/// In mode X, in the signal that suits it.
fn is_at_the_end(e: &Emulator) -> bool {
    let mut line = vec![0; e.video().width];
    e.line(e.video().height / 2, &mut line);
    e.screen() == Some("240p60-320") && line.contains(&0xFF_0000)
}

#[test]
fn a_slow_card_changes_only_the_time() {
    for late in [0, 1, 9] {
        let (mut e, mut card) = (start(), Card::new(late));
        assert_eq!(*e.progress(), Progress::Starting);
        run(&mut e, &mut card, 0..900);
        assert!(card.is_written() && is_at_the_end(&e), "{late}: {:?} {:?}", e.screen(), e.progress());
        assert_eq!(*e.progress(), Progress::Running);
    }
}

/// Also while it stands still for the card, and with a sector that never got there.
#[test]
fn a_state_goes_on_with_its_disk() {
    let (mut e, mut card) = (start(), Card::new(3));
    let mut states = Vec::new();
    for i in 0..60 {
        run(&mut e, &mut card, i * 13..(i + 1) * 13);
        states.push((e.save_state(), card.clone()));
    }
    for (i, (state, mut card)) in states.into_iter().enumerate() {
        card.wish = None;
        let mut fresh = start();
        fresh.load_state(&state).unwrap();
        assert!(fresh.save_state() == state, "{i}");
        run(&mut fresh, &mut card, 0..900);
        assert!(card.is_written() && is_at_the_end(&fresh), "{i}");
    }
}

/// Pictures until it says that it is stuck, with these keys held all the time.
fn stuck(e: &mut Emulator, card: &mut Card, keys: &[u8], pictures: u32) -> Option<u32> {
    let mut input = Input::default();
    keys.iter().for_each(|&k| input.keys.set(k, true));
    (0..pictures).find(|_| {
        e.run_frame(&input, &mut Vec::new());
        card.step(e);
        e.is_stuck()
    })
}

const CHORD: [u8; 3] = [0xE0, 0xE2, 0x4C];

/// All three in one picture, as a computer presses them. The BIOS hears of it wherever the program is, and at any speed.
#[test]
fn ctrl_alt_del_is_the_machines_own() {
    for speed in 0..4 {
        let mut e = Emulator::load_game(System::Pc, &Game { name: NAME, disks: &[&[]], first: 0, options: &[speed, 0] }, &roms(), 48_000, None).unwrap();
        let mut card = Card::new(1);
        run(&mut e, &mut card, 0..900);
        assert!(is_at_the_end(&e), "{speed}");
        assert_eq!(stuck(&mut e, &mut card, &CHORD, 300), None, "{speed}");
        assert!(!is_at_the_end(&e), "{speed}: it didn't start again");
        // From the beginning to the end once more.
        run(&mut e, &mut card, 0..900);
        assert!(is_at_the_end(&e), "{speed}");
    }
}

/// A program that has the interrupts off, and one that has the keyboard for itself and wants nothing of these keys.
#[test]
fn who_doesnt_hear_ctrl_alt_del_is_stuck() {
    let own = [
        0x31, 0xC0, 0x8E, 0xD8, // xor ax, ax; mov ds, ax
        0xFA, 0xC7, 0x06, 0x24, 0x00, 0x13, 0x7C, 0xA3, 0x26, 0x00, 0xFB, // cli; int 9 is at 0:7C13 now; sti
        0xF4, 0xEB, 0xFD, 0x90, // hlt, for ever
        0x50, 0xE4, 0x60, 0xB0, 0x20, 0xE6, 0x20, 0x58, 0xCF, // push ax; in al, 60h; end of interrupt; pop ax; iret
    ];
    for (program, end) in [(&[0xFA, 0xEB, 0xFE][..], "off"), (&own, "its own")] {
        let (mut e, mut card) = (start(), Card::new(0));
        card.image[..program.len()].copy_from_slice(program);
        // Held since before the start, that was for somebody else.
        assert_eq!(stuck(&mut e, &mut card, &CHORD, 300), None, "{end}");
        assert_eq!(stuck(&mut e, &mut card, &CHORD[..2], 100), None, "{end}");
        let at = stuck(&mut e, &mut card, &CHORD, 300);
        assert!(at.is_some_and(|n| (50..70).contains(&n)), "{end}: {at:?}");
        // Whoever goes back to a state of before begins anew.
        let state = e.save_state();
        e.load_state(&state).unwrap();
        assert!(!e.is_stuck(), "{end}");
    }
}

#[test]
fn what_is_no_disk_is_told() {
    let (mut e, mut card) = (start(), Card::new(0));
    card.image.truncate(1000);
    run(&mut e, &mut card, 0..30);
    assert!(matches!(e.progress(), Progress::Failed(why) if why.contains("too small")), "{:?}", e.progress());
    assert_eq!(start().load_state(b"nonsense"), Err(Error::State));
    // The fourth letter is the version. The next two are those with a modem and with a large picture.
    let state = start().save_state();
    for (by, why) in [(-2, Error::OlderState), (3, Error::NewerState)] {
        let mut other = state.clone();
        other[3] = other[3].wrapping_add_signed(by);
        assert_eq!(start().load_state(&other), Err(why));
    }
}

/// The one that is an app from a file: more memory.
fn start_large() -> Emulator {
    let known = |system| (system == System::Pc).then_some(Core::PC);
    Emulator::load_known(known, System::Pc, &Game { name: NAME, disks: &[], first: 0, options: &[] }, &Roms::default(), 48_000, None).unwrap()
}

fn memory(e: &mut Emulator) -> u64 {
    let std::task::Poll::Ready(Ok(entry)) = e.inside().entry("memory") else { panic!("no memory") };
    entry.size
}

#[test]
fn a_state_brings_its_memory_along() {
    let run_for = |e: &mut Emulator, card: &mut Card, n: u32| run(e, card, 0..n);
    let (mut small, mut small_card) = (start(), Card::new(0));
    let (mut large, mut large_card) = (start_large(), Card::new(0));
    assert_eq!((memory(&mut small), memory(&mut large)), (8 << 20, 16 << 20));
    run_for(&mut small, &mut small_card, 200);
    run_for(&mut large, &mut large_card, 200);
    let (of_small, of_large) = (small.save_state(), large.save_state());
    // No place for that much: nothing changes.
    assert_eq!(small.load_state(&of_large), Err(Error::State));
    assert!(small.save_state() == of_small);
    // The quick way, behind something else, and with its sum made later.
    for (machine, state) in [(&mut small, &of_small), (&mut large, &of_large)] {
        let mut out = vec![7; 21];
        machine.add_state(&mut out);
        let mut quick = out.split_off(21);
        assert!(out == [7; 21] && quick.len() == state.len());
        flyback_emu::state::Sealing::default().step(&mut quick, usize::MAX);
        assert!(quick == *state);
    }
    // A bad one of the other size, while it runs. The end is memory, so the sum has to find it, or its length.
    let mut bad = of_small.clone();
    bad.pop();
    assert!(large.load_state(&bad).is_err());
    assert!(large.save_state() == of_large && memory(&mut large) == 16 << 20);
    // One that runs, one that hasn't begun, and back again.
    for mut e in [large, start_large()] {
        e.load_state(&of_small).unwrap();
        assert_eq!(memory(&mut e), 8 << 20);
        assert!(e.save_state() == of_small);
        let mut card = small_card.clone();
        card.wish = None;
        run_for(&mut e, &mut card, 900);
        assert!(card.is_written() && is_at_the_end(&e));
        e.load_state(&of_large).unwrap();
        assert!(memory(&mut e) == 16 << 20 && e.save_state() == of_large);
    }
}

/// A state that was written by the first version that people had, in the middle of its program: `pc/state2.lz4`, never to be made anew. Its size
/// comes first.
#[test]
fn a_state_of_the_version_before() {
    let packed = include_bytes!("../pc/state2.lz4");
    let (size, packed) = packed.split_first_chunk().unwrap();
    let old = lz4_flex::block::decompress(packed, u32::from_le_bytes(*size) as usize).unwrap();
    assert_eq!(&old[..4], b"LBP2");
    for mut e in [start(), start_large()] {
        e.load_state(&old).unwrap();
        assert_eq!(memory(&mut e), 8 << 20);
        // Nothing is lost or made up: what it writes now is the same, but for the size of the memory behind the two settings.
        let mut new = e.save_state();
        assert_eq!(new.remove(20 + 2), 8);
        assert_eq!(&new[..4], b"LBP3");
        assert!(new[20..] == old[20..]);
        // The key is still to come, and the sector is written after it.
        let mut card = Card::new(0);
        run(&mut e, &mut card, 0..900);
        assert!(card.is_written() && is_at_the_end(&e));
    }
}

/// The disk of crates/pc/tests/high.asm: 640 by 480 with 256 colours. Its state has a version of its own, and goes back to one without.
#[test]
fn a_state_of_a_large_picture() {
    let (mut e, mut card) = (start(), Card::new(0));
    card.image[..SECTOR].copy_from_slice(include_bytes!("../../pc/tests/high.bin"));
    let mut before = Vec::new();
    for _ in 0..300 {
        e.run_frame(&Input::default(), &mut Vec::new());
        card.step(&mut e);
        // The last one before the picture, of a machine that is on.
        let state = e.save_state();
        if state.starts_with(b"LBP3") && state[20 + 3] == 1 {
            before = state;
        }
    }
    assert!(!before.is_empty());
    let picture = |e: &Emulator| {
        let mut lines = vec![0; e.video().width * e.video().height];
        lines.chunks_mut(e.video().width).enumerate().for_each(|(y, line)| e.line(y, line));
        lines
    };
    assert_eq!(e.screen(), Some("480i60"));
    let state = e.save_state();
    assert!(state.starts_with(b"LBP5") && picture(&e).contains(&0x56_3412));
    let mut fresh = start();
    fresh.load_state(&state).unwrap();
    assert!(fresh.save_state() == state);
    for e in [&mut e, &mut fresh] {
        let mut card = card.clone();
        card.wish = None;
        for _ in 0..30 {
            e.run_frame(&Input::default(), &mut Vec::new());
            card.step(e);
        }
    }
    assert!(picture(&fresh).contains(&0x56_3412));
    fresh.load_state(&before).unwrap();
    assert!(fresh.save_state() == before);
}

/// The later jobs first, each on a thread of its own.
struct Threads;

impl Crew for Threads {
    fn hands(&self) -> usize {
        4
    }

    fn work(&self, jobs: &mut [Job]) {
        std::thread::scope(|s| jobs.iter_mut().rev().for_each(|job| _ = s.spawn(job)));
    }
}

/// The disk of crates/pc/tests/sound.asm.
#[test]
fn it_sounds_the_same_with_helpers_and_after_a_state() {
    let mut card = Card::new(0);
    card.image[..SECTOR].copy_from_slice(include_bytes!("../../pc/tests/sound.bin"));
    let (mut one, mut other, mut its) = (start(), start(), card.clone());
    let mut sound = [Vec::new(), Vec::new()];
    for i in 0..500 {
        one.run_frame(&Input::default(), &mut sound[0]);
        other.run_frame_with(&Input::default(), &mut sound[1], &Threads);
        card.step(&mut one);
        its.step(&mut other);
        if i == 400 {
            assert!(one.save_state() == other.save_state());
        }
        if i >= 400 && i % 20 == 0 {
            // Both, as they stand still then until they have found and read their disks again.
            let state = one.save_state();
            (one, other) = (start(), start());
            [&mut one, &mut other].into_iter().for_each(|e| e.load_state(&state).unwrap());
        }
    }
    assert!(sound[0].len().abs_diff(500 * 48_000 / 60) < 1000);
    let differs = (0..sound[0].len()).find(|i| sound[0][*i] != sound[1][*i]);
    assert_eq!(differs.map(|i| (i / 800, sound[0][i], sound[1][i])), None, "picture, one and other");
    let end = &sound[0][300 * 800..380 * 800];
    assert!(end.chunks(800).all(|part| part.iter().any(|v| v[0].unsigned_abs() > 4000)), "it is silent");
}

/// With memory for code of its own the machine does the same, picture for picture, also after it was switched off and with a state.
#[cfg(all(target_arch = "aarch64", target_os = "linux"))]
#[test]
fn translated_code_does_the_same() {
    use flyback_emu::Zone;
    let (mut one, mut other) = (start(), start());
    let (mut card, mut its) = (Card::new(0), Card::new(0));
    // As much as the kernel gives, 4 MB.
    other.translate_into(Zone::of_linux(1 << 20));
    for i in 0..600 {
        run(&mut one, &mut card, i..i + 1);
        run(&mut other, &mut its, i..i + 1);
        if i % 50 == 0 {
            assert!(one.save_state() == other.save_state(), "picture {i}");
        }
        if i == 300 {
            // Both, as they stand still then until they have read their disks again. All that was translated is gone.
            let state = one.save_state();
            for e in [&mut one, &mut other] {
                e.load_state(&state).unwrap();
            }
        }
    }
    assert!(is_at_the_end(&one) && is_at_the_end(&other));
}
