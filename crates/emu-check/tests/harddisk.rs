//! The Amiga's hard disk: whatever the card needs to answer, the machine does the same.

use std::task::Poll;

use luneo_beam_emu::{Emulator, Error, Game, Input, MOST, Mouse, Progress, System, Told, Wish};
use luneo_beam_emu_check::amiga::{READS, ROUNDS, SECTORS_USED, WRITES, hard_disk_user};
use luneo_beam_emu_check::roms;

const NAME: &str = "Work.HDF";
const SECTOR: usize = 512;

/// A folder with one file.
#[derive(Clone)]
struct Card {
    image: Vec<u8>,
    /// Pictures until an answer: these in turn.
    late: &'static [u32],
    turn: usize,
    wish: Option<(u32, Wish)>,
}

impl Card {
    fn new(late: &'static [u32]) -> Self {
        // Numbers that say where they are, and nothing that looks like a file system.
        let sectors = SECTORS_USED + READS + 100;
        let image = (0..sectors * 128).flat_map(|i| (i ^ 0x5A5A_0000).to_be_bytes()).collect();
        Self { image, late, turn: 0, wish: None }
    }

    /// Between two pictures.
    fn step(&mut self, e: &mut Emulator) {
        if self.wish.is_none() {
            self.wish = e.wants().map(|wish| (self.late[self.turn % self.late.len()], wish));
            self.turn += 1;
        } else {
            assert_eq!(e.wants(), None, "two at a time");
        }
        match &mut self.wish {
            Some((0, _)) => {
                let answer = self.answer();
                e.told(&answer);
            }
            Some((left, _)) => *left -= 1,
            None => {}
        }
    }

    fn answer(&mut self) -> Told {
        match self.wish.take().unwrap().1 {
            Wish::Names => Told::Names(vec![("other.hdf".into(), 5), (NAME.into(), self.image.len() as u64)]),
            Wish::Read { file, from, len } => {
                assert!(file == NAME && len <= MOST);
                let from = (from as usize).min(self.image.len());
                Told::Read(self.image[from..(from + len).min(self.image.len())].to_vec())
            }
            Wish::Write { file, from, data } => {
                assert!(file == NAME && data.len() <= MOST && !data.is_empty());
                self.image[from as usize..][..data.len()].copy_from_slice(&data);
                Told::Written
            }
        }
    }
}

fn start() -> Emulator {
    let disk = hard_disk_user();
    Emulator::load_game(System::Amiga, &Game { name: NAME, disks: &[&disk], first: 0, options: &[] }, &roms(), 48_000, None).unwrap()
}

fn register(e: &mut Emulator, name: &str) -> u32 {
    let mut text = [0; 16];
    let Poll::Ready(Ok(n)) = e.inside().read(name, 0, &mut text) else { panic!("no {name}") };
    u32::from_str_radix(std::str::from_utf8(&text[..n]).unwrap().trim().trim_start_matches('$'), 16).unwrap()
}

/// Until all rounds are done and nothing is left to be written. The sum of the program, and the pictures it took.
fn finish(e: &mut Emulator, card: &mut Card) -> (u32, u32) {
    for i in 0..20_000 {
        e.run_frame(&Input::default(), &mut Vec::new());
        card.step(e);
        if register(e, "cpu/d5") == ROUNDS && card.wish.is_none() {
            // What is still to be written doesn't need a picture: so it is ended without a loss.
            while let Some(wish) = e.wants() {
                card.wish = Some((0, wish));
                let answer = card.answer();
                e.told(&answer);
            }
            assert_eq!(register(e, "cpu/d3"), 0, "errors");
            return (register(e, "cpu/d4"), i);
        }
    }
    panic!("round {} of {ROUNDS}, error {}", register(e, "cpu/d5"), register(e, "cpu/d3"));
}

/// What the program has to do, without an Amiga.
fn wanted() -> (u32, Vec<u8>) {
    let mut image = Card::new(&[0]).image;
    let mut sum = 0u32;
    for round in 0..ROUNDS {
        let place = |factor: u32| (round * factor % SECTORS_USED) as usize * SECTOR;
        for long in image[place(1237)..][..WRITES as usize * SECTOR].as_chunks_mut::<4>().0 {
            sum += 1;
            *long = sum.to_be_bytes();
        }
        sum = image[place(3571)..][..READS as usize * SECTOR].as_chunks::<4>().0.iter().fold(sum, |s, l| s.wrapping_add(u32::from_be_bytes(*l)));
    }
    (sum, image)
}

#[test]
fn a_slow_card_changes_nothing_but_the_time() {
    let (sum, image) = wanted();
    let mut took = Vec::new();
    for late in [&[0][..], &[7], &[1, 0, 12, 3, 0, 0, 5]] {
        let mut card = Card::new(late);
        let (now, pictures) = finish(&mut start(), &mut card);
        assert_eq!(now, sum, "{late:?}");
        assert!(card.image == image, "{late:?}: something else on the hard disk");
        took.push(pictures);
    }
    assert!(took[0] + 200 < took[1], "{took:?}");
}

/// Also in the middle of a picture, and with sectors that are still on their way to the card.
#[test]
fn goes_on_from_a_state_with_the_card_of_then() {
    let (sum, image) = wanted();
    let mut card = Card::new(&[2, 0, 4]);
    let mut e = start();
    let mut states = Vec::new();
    for i in 0..900 {
        e.run_frame(&Input::default(), &mut Vec::new());
        card.step(&mut e);
        if i % 37 == 0 {
            states.push((e.save_state(), card.clone()));
        }
    }
    let pending = states.iter().filter(|(_, card)| matches!(card.wish, Some((_, Wish::Write { .. })))).count();
    assert!(pending > 3, "{pending}");
    for (i, (state, mut card)) in states.into_iter().enumerate() {
        // What was on its way hasn't got there: the power went.
        card.wish = None;
        let mut fresh = start();
        fresh.load_state(&state).unwrap();
        assert!(fresh.save_state() == state, "{i}");
        assert_eq!(finish(&mut fresh, &mut card).0, sum, "{i}");
        assert!(card.image == image, "{i}");
    }
}

#[test]
fn it_stands_still_without_sound() {
    let mut e = start();
    let mut sound = Vec::new();
    for _ in 0..50 {
        e.run_frame(&Input { mouse: Mouse { x: 3, ..Mouse::default() }, ..Input::default() }, &mut sound);
    }
    let wanted = 50 * 48_000 * e.video().ticks as usize / e.video().clock as usize;
    assert!(sound.len().abs_diff(wanted) < 60 && sound.iter().all(|s| *s == [0; 2]), "{} not {wanted}", sound.len());
    assert_eq!(*e.progress(), Progress::Starting);
    // Nobody else's.
    let state = e.save_state();
    assert_eq!(Emulator::load(System::Amiga, "a.adf", &hard_disk_user(), &roms(), 0, None).unwrap().load_state(&state), Err(Error::State));
}

#[test]
fn what_cannot_be_used_is_told() {
    let table = {
        let mut card = Card::new(&[0]);
        card.image[2 * SECTOR..][..4].copy_from_slice(b"RDSK");
        card
    };
    let small = Card { image: vec![0; 1000], ..Card::new(&[0]) };
    for (mut card, why) in [(table, "partitions"), (small, "too small")] {
        let before = card.image.clone();
        let mut e = start();
        for _ in 0..200 {
            e.run_frame(&Input::default(), &mut Vec::new());
            card.step(&mut e);
        }
        assert!(matches!(e.progress(), Progress::Failed(text) if text.contains(why)), "{:?}", e.progress());
        assert!(card.image == before);
    }
    // The card fails, at the start and later on: the program is told, and the machine goes on.
    for after in [0, 2, 9] {
        let (mut card, mut e) = (Card::new(&[0]), start());
        let mut wishes = 0;
        for _ in 0..1500 {
            e.run_frame(&Input::default(), &mut Vec::new());
            if wishes <= after {
                card.step(&mut e);
                wishes = card.turn - 1;
                if e.wants().is_some() {
                    wishes = after + 1;
                    e.told(&Told::Failed("no card".into()));
                }
            }
        }
        assert!(matches!(e.progress(), Progress::Failed(text) if text.contains("no card")), "{after}: {:?}", e.progress());
        assert!(after == 0 || register(&mut e, "cpu/d3") != 0, "{after}");
    }
}

/// Without a disk beside it, as somebody starts it whose system is on it.
#[test]
fn it_needs_no_other_disk() {
    let mut e = Emulator::load_game(System::Amiga, &Game { name: NAME, disks: &[], first: 0, options: &[] }, &roms(), 48_000, None).unwrap();
    let mut card = Card::new(&[0]);
    for _ in 0..100 {
        e.run_frame(&Input::default(), &mut Vec::new());
        card.step(&mut e);
    }
    assert!(!e.has_disk() && e.disk(0).is_none() && !e.insert(0, Some(0)) && e.save_changes().is_none());
    let state = e.save_state();
    assert_eq!(Emulator::changes_in(System::Amiga, &state), None);
    e.load_state(&state).unwrap();
    assert!(e.save_changes().is_none() && e.save_state() == state);
}
