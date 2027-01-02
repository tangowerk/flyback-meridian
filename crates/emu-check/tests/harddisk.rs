//! The Amiga's hard disk: whatever the card needs to answer, the machine does the same.

use std::task::Poll;

use flyback_emu::{Emulator, Error, Game, Input, JOURNAL, MOST, Mouse, Progress, System, Told, Wish};
use flyback_emu_check::amiga::{ROUNDS, after_hard_disk_user, after_rounds, hard_disk, hard_disk_user};
use flyback_emu_check::roms;

const NAME: &str = "Work.HDF";
const SECTOR: usize = 512;

/// A folder with one file.
#[derive(Clone)]
struct Card {
    image: Vec<u8>,
    /// Empty: there is none.
    journal: Vec<u8>,
    /// Pictures until an answer: these in turn.
    late: &'static [u32],
    turn: usize,
    wish: Option<(u32, Wish)>,
}

impl Card {
    fn new(late: &'static [u32]) -> Self {
        Self { image: hard_disk(), journal: vec![0; 8 << 20], late, turn: 0, wish: None }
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

    fn file(&mut self, name: &str) -> &mut Vec<u8> {
        assert!([NAME, JOURNAL].contains(&name));
        if name == NAME { &mut self.image } else { &mut self.journal }
    }

    fn answer(&mut self) -> Told {
        match self.wish.take().unwrap().1 {
            Wish::Names => Told::Names(vec![("other.hdf".into(), 5), (NAME.into(), self.image.len() as u64)]),
            Wish::Journal if self.journal.is_empty() => Told::Failed("no room".into()),
            Wish::Journal => Told::Journal { size: self.journal.len() as u64, whose: 1, seed: self.turn as u64, note: String::new() },
            Wish::Read { file, from, len } => {
                assert!(len <= MOST);
                let all = self.file(&file);
                let from = (from as usize).min(all.len());
                Told::Read(all[from..(from + len).min(all.len())].to_vec())
            }
            Wish::Write { file, from, data } => {
                assert!(data.len() <= MOST && !data.is_empty());
                self.file(&file)[from as usize..][..data.len()].copy_from_slice(&data);
                Told::Written
            }
            other => panic!("a disk needs only files, not {other:?}"),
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

fn wanted() -> (u32, Vec<u8>) {
    let mut image = hard_disk();
    (after_hard_disk_user(&mut image), image)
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

/// Ctrl and both Amiga keys: the memory stays, the hard disk keeps what was written, and the machine starts again.
#[test]
fn the_keyboard_restarts_it() {
    for (keys, pause) in [([0xE0, 0xE3, 0xE7], 200), ([0xE4, 0xE3, 0x65], 1)] {
        let mut card = Card::new(&[2, 0, 4]);
        let mut e = start();
        let mut run = |e: &mut Emulator, input: &Input| {
            e.run_frame(input, &mut Vec::new());
            card.step(e);
        };
        while register(&mut e, "cpu/d5") < 40 {
            run(&mut e, &Input::default());
        }
        assert!(matches!(e.inside().write("memory", 0x7_0000, b"stays"), Poll::Ready(Ok(()))));
        let mut input = Input::default();
        keys.iter().for_each(|k| input.keys.set(*k, true));
        // How far it came: its sectors are written at the beginning of a round.
        let rounds = register(&mut e, "cpu/d5");
        run(&mut e, &input);
        let state = e.save_state();
        for _ in 1..pause {
            run(&mut e, &input);
        }
        // It stands at its beginning, also in a state.
        assert_eq!(register(&mut e, "cpu/pc"), 0xFC_0008);
        let mut other = start();
        other.load_state(&state).unwrap();
        assert_eq!(register(&mut other, "cpu/pc"), 0xFC_0008);
        let again = (0..300).any(|_| {
            run(&mut e, &Input::default());
            register(&mut e, "cpu/d5") < rounds
        });
        assert!(again, "it didn't start again");
        let mut memory = [0; 5];
        assert!(matches!(e.inside().read("memory", 0x7_0000, &mut memory), Poll::Ready(Ok(5))) && memory == *b"stays", "{memory:?}");
        let sum = finish(&mut e, &mut card).0;
        let fits = |rounds| {
            let mut image = hard_disk();
            after_rounds(&mut image, rounds);
            (after_hard_disk_user(&mut image), image) == (sum, card.image.clone())
        };
        assert!(fits(rounds) || fits(rounds + 1), "something else on the hard disk after {rounds} rounds");
    }
}

/// The disk went on after the state: it goes back with it, also in the machine that made it.
#[test]
fn a_state_takes_its_disk_along() {
    let (sum, image) = wanted();
    let mut card = Card::new(&[1, 0]);
    let mut e = start();
    let mut states = Vec::new();
    let before = card.image.clone();
    while register(&mut e, "cpu/d5") < ROUNDS {
        e.run_frame(&Input::default(), &mut Vec::new());
        card.step(&mut e);
        if states.len() < 4 && register(&mut e, "cpu/d5") == (states.len() as u32 + 1) * 20 {
            states.push(e.save_state());
        }
    }
    assert_eq!(finish(&mut e, &mut card).0, sum);
    assert!(card.image == image && image != before);
    for (i, state) in states.iter().enumerate().rev() {
        card.wish = None;
        e.load_state(state).unwrap();
        assert!(e.save_state() == *state);
        assert_eq!(finish(&mut e, &mut card).0, sum, "{i}");
        assert!(card.image == image);
        // The same after a restart, with the end of it on the card.
        let (mut fresh, mut card) = (start(), Card { wish: None, ..card.clone() });
        fresh.load_state(state).unwrap();
        assert_eq!(finish(&mut fresh, &mut card).0, sum, "{i}");
        assert!(card.image == image);
    }
}

/// Then it is refused, or the machine begins from the beginning, and nothing on the disk is touched for it.
#[test]
fn a_state_without_its_disk_is_none() {
    let mut card = Card::new(&[0]);
    let mut e = start();
    for _ in 0..300 {
        e.run_frame(&Input::default(), &mut Vec::new());
        card.step(&mut e);
    }
    let state = e.save_state();
    let (sum, _) = finish(&mut e, &mut card);
    for journal in [Vec::new(), vec![0; 8 << 20]] {
        let mut card = Card { journal, wish: None, ..card.clone() };
        let mut fresh = start();
        fresh.load_state(&state).unwrap();
        for _ in 0..30 {
            fresh.run_frame(&Input::default(), &mut Vec::new());
            card.step(&mut fresh);
        }
        assert!(register(&mut fresh, "cpu/d5") < 2, "it went on");
        assert_eq!(fresh.load_state(&state), Err(Error::State));
        // The sum depends on what is on the disk: here it is what the first run left.
        assert_ne!(finish(&mut fresh, &mut card).0, sum);
        assert!(matches!(fresh.progress(), Progress::Failed(text) if text.contains("from the beginning")), "{:?}", fresh.progress());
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
    let table = Card { image: divided(false), ..Card::new(&[0]) };
    let small = Card { image: vec![0; 1000], ..Card::new(&[0]) };
    for (mut card, why) in [(table, "without partitions"), (small, "too small")] {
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
    for after in 0..12 {
        let (mut card, mut e) = (Card::new(&[0]), start());
        for _ in 0..1500 {
            e.run_frame(&Input::default(), &mut Vec::new());
            if card.turn < after {
                card.step(&mut e);
            } else if e.wants().is_some() {
                e.told(&Told::Failed("no card".into()));
            }
        }
        assert!(matches!(e.progress(), Progress::Failed(text) if text.contains("no card")), "{after}: {:?}", e.progress());
        assert!(register(&mut e, "cpu/d3") != 0, "{after}");
    }
}

/// As `part` makes it: a table, and three partitions if it is to have some. The second is as large as the disk of the program.
fn divided(has_parts: bool) -> Vec<u8> {
    use flyback_platter::{Medium, Res, Table, change::{self, Form, New}};
    struct File(std::cell::RefCell<Vec<u8>>);
    impl Medium for File {
        fn blocks(&self) -> u64 {
            (self.0.borrow().len() / SECTOR) as u64
        }
        async fn read(&self, at: u64, count: u32) -> Res<Vec<u8>> {
            Ok(self.0.borrow()[at as usize * SECTOR..][..count as usize * SECTOR].to_vec())
        }
        async fn write(&self, at: u64, data: Vec<u8>) -> Res<()> {
            self.0.borrow_mut()[at as usize * SECTOR..][..data.len()].copy_from_slice(&data);
            Ok(())
        }
        async fn store(&self) -> Res<()> {
            Ok(())
        }
    }
    let file = File(vec![0; 20_000 * SECTOR].into());
    let work = async {
        Table::blank(&file, true, 0)?.store(&file).await?;
        for (form, label, len) in [(Form::Ffs, "First", 1024), (Form::Ofs, "Work", 8384), (Form::Ofs, "Rest", 4096)].into_iter().filter(|_| has_parts) {
            let gap = Table::of(&file).await?.gaps()[0];
            change::add(&file, (gap.0, len), &New { form, label: label.into(), serial: 0, now: 0 }, &mut |_, _| ()).await?;
        }
        Res::Ok(())
    };
    let mut work = std::pin::pin!(work);
    let Poll::Ready(done) = work.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) else { panic!("it waits") };
    done.unwrap();
    file.0.take()
}

/// The machine has the partition from which it starts, and nothing else of the image is touched. Also after a state.
#[test]
fn a_partition_is_its_disk() {
    let mut image = divided(true);
    // The one in the middle starts, not the first.
    let of_block = |image: &mut Vec<u8>, at: usize, starts: u8| {
        let b = &mut image[at * SECTOR..][..SECTOR];
        assert_eq!(b[..4], *b"PART");
        b[23] = starts;
    };
    of_block(&mut image, 1, 0);
    of_block(&mut image, 2, 1);
    let from = (128 + 1024) * SECTOR;
    let mut wanted = image.clone();
    let sum = after_hard_disk_user(&mut wanted[from..][..8384 * SECTOR]);
    let mut card = Card { image, ..Card::new(&[0, 3, 1]) };
    let mut e = start();
    let mut seen = Vec::new();
    for i in 0..300 {
        e.run_frame(&Input::default(), &mut Vec::new());
        card.step(&mut e);
        if i == 250 {
            seen = e.save_state();
        }
    }
    e.load_state(&seen).unwrap();
    assert_eq!(finish(&mut e, &mut card).0, sum);
    assert!(card.image == wanted && e.disk(0) == Some(0));
}

/// A disk with the system stays in the drive as long as nothing is on the hard disk.
#[test]
fn what_starts() {
    for (has_file, drive) in [(false, Some(0)), (true, None)] {
        let mut image = divided(true);
        // An entry of its root folder.
        image[(128 + (1024 + 1) / 2) * SECTOR + 30] = has_file as u8;
        let mut card = Card { image, ..Card::new(&[0]) };
        let mut e = start();
        for _ in 0..50 {
            e.run_frame(&Input::default(), &mut Vec::new());
            card.step(&mut e);
        }
        assert_eq!(e.disk(0), drive);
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
