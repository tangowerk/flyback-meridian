//! The Neo Geo with a board and a cartridge of our own, which reach it in pieces as on the Pi: loading, picture, states, batteries, and what it
//! says if something is wrong.

use flyback_emu::{Core, Crew, Emulator, Error, Game, Input, Job, Pad, Progress, Roms, System, Told, Wish};
use flyback_emu_check::neogeo::{board, busy, cartridge, plain, zip};

fn start(changes: Option<&[u8]>) -> Emulator {
    start_as(changes, &[])
}

fn start_as(changes: Option<&[u8]>, options: &[usize]) -> Emulator {
    let known = |system| (system == System::NeoGeo).then_some(Core::NEOGEO);
    Emulator::load_known(known, System::NeoGeo, &Game { name: "a.zip", disks: &[], first: 0, options }, &Roms::default(), 48_000, changes).expect("it starts")
}

/// So many pictures; whatever it wants comes from these.
fn run(e: &mut Emulator, pictures: usize, board: Option<&[u8]>, game: &[u8]) {
    for _ in 0..pictures {
        e.run_frame(&Input::default(), &mut Vec::new());
        let Some(wish) = e.wants() else { continue };
        let read = |from: &[u8], at: u64, len: usize| Told::Read(from[from.len().min(at as usize)..from.len().min(at as usize + len)].to_vec());
        e.told(&match &wish {
            Wish::Names => Told::Names(vec![("other.zip".into(), 1), ("A.ZIP".into(), game.len() as u64)]),
            Wish::Read { file, from, len } if file == "/roms/neogeo/neogeo.zip" => board.map_or(Told::Failed("no such file".into()), |b| read(b, *from, *len)),
            Wish::Read { file, from, len } if file == "a.zip" => read(game, *from, *len),
            Wish::Read { .. } => Told::Failed("no such file".into()),
            Wish::Time => Told::Time { now: 1_000_000_000, zone: 0 },
            _ => panic!("{wish:?}"),
        });
    }
}

fn counter(e: &mut Emulator) -> u16 {
    word(e, 0x10_0000)
}

fn word(e: &mut Emulator, at: usize) -> u16 {
    let mut bytes = [0; 2];
    while e.inside().read("memory", at as u64, &mut bytes) != std::task::Poll::Ready(Ok(2)) {}
    u16::from_be_bytes(bytes)
}

fn dot(e: &Emulator, x: usize, y: usize) -> u32 {
    let mut line = [0; 320];
    e.line(y, &mut line);
    line[x]
}

#[test]
fn plays_from_pieces() {
    let (board, game) = (board(), cartridge(plain));
    let mut e = start(None);
    assert_eq!(*e.progress(), Progress::Starting);
    run(&mut e, 40, Some(&board), &game);
    assert_eq!(*e.progress(), Progress::Running);
    // Colours that are not dark have the lowest of their six bits set. Red, the sprite from 20 and 10 on, the letter in the sixth column of the fifth row, of which two aren't seen.
    assert_eq!([(19, 10), (20, 9), (20, 10), (35, 25), (36, 25), (40, 16), (47, 23), (48, 23)].map(|(x, y)| dot(&e, x, y)), [0xFF_0404, 0xFF_0404, 0xFF_FFFF, 0xFF_FFFF, 0xFF_0404, 0x04_FF04, 0x04_FF04, 0xFF_0404]);
    assert_eq!((word(&mut e, 0xD0_0010), word(&mut e, 0xD0_0012)), (0x1234, 0));

    // A state goes on in this one, and in one that has yet to load its game.
    let (state, then) = (e.save_state(), counter(&mut e));
    run(&mut e, 5, None, &game);
    let later = counter(&mut e);
    assert!(later > then + 1000, "{then} {later}");
    e.load_state(&state).unwrap();
    assert_eq!(counter(&mut e), then);
    let mut other = start(None);
    other.load_state(&state).unwrap();
    assert_eq!(other.save_state(), state);
    while *other.progress() == Progress::Starting {
        run(&mut other, 1, Some(&board), &game);
    }
    assert_eq!(*other.progress(), Progress::Running);
    assert_eq!(counter(&mut other), then);
    assert_eq!(e.load_state(b"LBN1 nonsense, and long enough"), Err(Error::State));

    // What the battery keeps comes back without a state, but not into another game.
    let changes = e.save_changes().expect("something was written");
    assert_eq!(e.save_changes(), None);
    assert_eq!(Emulator::changes_known(|_| Some(Core::NEOGEO), System::NeoGeo, &state), Some(&changes[..]));
    let quiet = cartridge(|_| 0);
    let mut other = start(Some(&changes));
    run(&mut other, 40, Some(&board), &quiet);
    assert_eq!(*other.progress(), Progress::Running);
}

/// In another order, as if others were faster.
struct Backwards;

impl Crew for Backwards {
    fn hands(&self) -> usize {
        3
    }

    fn work(&self, jobs: &mut [Job]) {
        jobs.iter_mut().rev().for_each(|job| job());
    }
}

/// A crew changes nothing.
/// The one for the profile does something all the time: pictures are counted, everything moves, and there is a sound.
#[test]
fn is_busy() {
    let (board, game) = (board(), busy());
    let mut e = start(None);
    run(&mut e, 100, Some(&board), &game);
    assert_eq!(*e.progress(), Progress::Running);
    let look = |e: &mut Emulator| (word(e, 0x10_0002), (0..96).map(|i| word(e, 0x10_1000 + 16 * i)).collect::<Vec<_>>());
    let (then, places) = look(&mut e);
    let mut sound = Vec::new();
    (0..60).for_each(|_| e.run_frame(&Input::default(), &mut sound));
    let (now, others) = look(&mut e);
    assert_eq!(now, then + 60);
    assert_eq!(places.iter().zip(&others).filter(|(a, b)| a == b).count(), 0, "{places:?}");
    assert!(others.iter().all(|x| *x <= 310), "{others:?}");
    assert!(sound.iter().any(|s| s[0].unsigned_abs() > 1000));
}

#[test]
fn others_help() {
    let (board, game) = (board(), cartridge(plain));
    let [mut one, mut other] = [(); 2].map(|_| start(None));
    [&mut one, &mut other].into_iter().for_each(|e| run(e, 40, Some(&board), &game));
    let mut sounds = [Vec::new(), Vec::new()];
    for _ in 0..10 {
        one.run_frame(&Input::default(), &mut sounds[0]);
        other.run_frame_with(&Input::default(), &mut sounds[1], &Backwards);
        let whole = |e: &Emulator| (0..224).flat_map(|y| (0..320).map(move |x| (x, y))).step_by(7).map(|(x, y)| dot(e, x, y)).collect::<Vec<_>>();
        assert!(whole(&one) == whole(&other));
    }
    assert!(sounds[0] == sounds[1] && one.save_state() == other.save_state());
}

/// The same input gives the same picture, sound and state, with every setting; going back to a mark, too.
#[test]
fn goes_the_same_way() {
    let (board, game) = (board(), cartridge(plain));
    let on = |e: &mut Emulator, sound: &mut Vec<[i16; 2]>| {
        for i in 0..20 {
            let mut input = Input::default();
            input.pads[0] = Pad(1 << (i % 12));
            e.run_frame(&input, sound);
        }
        ((0..224).map(|y| dot(e, 30, y)).collect::<Vec<_>>(), e.save_state())
    };
    for option in 0..System::NeoGeo.options()[0].values.len() {
        let [mut one, mut other] = [(); 2].map(|_| start_as(None, &[option]));
        [&mut one, &mut other].into_iter().for_each(|e| run(e, 40, Some(&board), &game));
        assert_eq!(*one.progress(), Progress::Running);
        let (mut sounds, mut mark) = ([Vec::new(), Vec::new()], Vec::new());
        one.mark(&mut mark);
        let first = on(&mut one, &mut sounds[0]);
        assert!(first == on(&mut other, &mut sounds[1]) && sounds[0] == sounds[1], "{option}");
        // 20 pictures at 59.185 Hz.
        assert!((16_200..16_240).contains(&sounds[0].len()), "{}", sounds[0].len());
        one.back_to(&mark).unwrap();
        assert!(first == on(&mut one, &mut Vec::new()), "{option}: another way from a mark");
    }
}

/// Looking at pictures of later changes nothing: not what is heard, nor what is shown or kept.
#[test]
fn looks_ahead_and_comes_back() {
    let (board, game) = (board(), cartridge(plain));
    let [mut one, mut other] = [(); 2].map(|_| start(None));
    [&mut one, &mut other].into_iter().for_each(|e| run(e, 40, Some(&board), &game));
    let mut sounds = [Vec::new(), Vec::new()];
    for i in 0..60 {
        let mut input = Input::default();
        input.pads[0] = Pad(1 << (i / 5 % 12));
        for (e, sound) in [&mut one, &mut other].into_iter().zip(&mut sounds) {
            e.set_sound_rate(48_000);
            e.run_frame(&input, sound);
        }
        let mut mark = Vec::new();
        assert!(other.mark(&mut mark));
        (0..1 + i % 2).for_each(|_| other.run_ahead(&input, &flyback_emu::Alone));
        other.back_to(&mark).unwrap();
        let mut again = Vec::new();
        assert!(other.mark(&mut again) && again == mark, "{i}: another mark");
    }
    assert!(sounds[0] == sounds[1] && one.save_state() == other.save_state());
    // Cut off, it is an error.
    let mut mark = Vec::new();
    other.mark(&mut mark);
    for size in [0, 3, 40, mark.len() - 1] {
        assert!(other.clone().back_to(&mark[..size]).is_err(), "{size}");
    }
}

/// What somebody has kept in between is of later: after going back it is to be kept once more.
#[test]
fn batteries_go_back() {
    let (mut e, mut mark) = (start(None), Vec::new());
    run(&mut e, 40, Some(&board()), &cartridge(plain));
    assert!(e.mark(&mut mark) && e.save_changes().is_some() && e.save_changes().is_none());
    e.back_to(&mark).unwrap();
    assert!(e.save_changes().is_some() && e.save_changes().is_none());
    mark.clear();
    e.mark(&mut mark);
    e.back_to(&mark).unwrap();
    assert!(e.save_changes().is_none(), "nothing was written since");
}

#[test]
fn says_what_is_wrong() {
    let (board, game) = (board(), cartridge(plain));
    let failed = |board: Option<&[u8]>, game: &[u8]| {
        let mut e = start(None);
        run(&mut e, 40, board, game);
        // It can be read, too.
        assert!((0..224).any(|y| (0..320).any(|x| dot(&e, x, y) != 0)));
        let Progress::Failed(why) = e.progress() else { panic!("{:?}", e.progress()) };
        why.clone()
    };
    assert!(failed(None, &game).contains("/roms/neogeo/neogeo.zip"));
    assert!(failed(Some(&zip(&[("sfix.sfix", vec![0; 9])])), &game).starts_with("sp-s2.sp1 is missing"));
    assert!(failed(Some(&board), &zip(&[("readme.txt", vec![0; 9])])).starts_with("Not a game for the Neo Geo"));
    assert!(failed(Some(&board), &cartridge(|i| (i.wrapping_mul(0x9E37_79B9) >> 13) as u8)).contains("encrypted"));
    // Without letters its sprites are encrypted, but the program may be for another machine: its stack says so.
    let bare = |stack: u8| {
        let mut program = vec![0; 0x110];
        program[0] = stack;
        // Each word has its lower half first.
        program[0x100..0x108].copy_from_slice(b"EN-OEG\0O");
        zip(&[("999-p1.p1", program), ("999-m1.m1", vec![0; 2]), ("999-c1.c1", vec![0; 128]), ("999-c2.c2", vec![0; 128])])
    };
    assert!(failed(Some(&board), &bare(0x10)).contains("encrypted"));
    assert!(failed(Some(&board), &bare(0x20)).contains("another machine"));
    assert!(failed(Some(&board), &game[..game.len() - 30]).contains(".zip"));
    // What is saved of such a start is no reason to complain later.
    let mut e = start(None);
    run(&mut e, 40, None, &game);
    let state = e.save_state();
    let mut e = start(None);
    e.load_state(&state).unwrap();
    run(&mut e, 40, Some(&board), &game);
    assert_eq!(*e.progress(), Progress::Running);
}

/// What the kernel links, and what cards and updates bring instead, are the same list. Here the one for tests is in it.
#[test]
fn the_kernel_has_what_nobody_brings() {
    // The shell has those that are texts.
    System::ALL.iter().for_each(|s| assert_eq!(flyback_emu::built_in(*s).is_some() || s.is_text(), s.is_built_in(), "{s:?}"));
}
