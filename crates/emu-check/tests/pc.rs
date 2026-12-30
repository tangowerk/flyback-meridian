//! The PC with its hard disk on the card: however long the card takes, the program does the same. It is that of crates/pc/tests/boot.asm:
//! a key, a sector read and written the other way round, colours, a key, mode X.

use luneo_beam_emu::{Crew, Emulator, Error, Game, Input, JOURNAL, Job, MOST, Progress, System, Told, Wish};
use luneo_beam_emu_check::{roms, samples};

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

#[test]
fn what_is_no_disk_is_told() {
    let (mut e, mut card) = (start(), Card::new(0));
    card.image.truncate(1000);
    run(&mut e, &mut card, 0..30);
    assert!(matches!(e.progress(), Progress::Failed(why) if why.contains("too small")), "{:?}", e.progress());
    assert_eq!(start().load_state(b"nonsense"), Err(Error::State));
    // The fourth letter is the version.
    let state = start().save_state();
    for (by, why) in [(-1, Error::OlderState), (1, Error::NewerState)] {
        let mut other = state.clone();
        other[3] = other[3].wrapping_add_signed(by);
        assert_eq!(start().load_state(&other), Err(why));
    }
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
    use luneo_beam_emu::Zone;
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
            [&mut one, &mut other].map(|e| e.load_state(&state).unwrap());
        }
    }
    assert!(is_at_the_end(&one) && is_at_the_end(&other));
}
