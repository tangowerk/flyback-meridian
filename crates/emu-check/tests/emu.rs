//! What crates/emu promises, with our own free ROMs and programs.

use badline_core::c64::C64;
use badline_core::media::crt::{Chip, ChipKind, Crt};
use luneo_beam_emu::{Emulator, Error, Game, Input, Pad, Progress, Roms, System, sum};
use luneo_beam_emu_check::{DOS, KERNAL, PROBE, image, roms};

const RATE: u32 = 48_000;

/// Without the noise of its drive, which no state knows.
fn load(name: &str, data: &[u8]) -> Emulator {
    let mut e = Emulator::load(System::C64, name, data, &roms(), RATE, None).unwrap();
    e.set_drive_sound(0);
    e
}

/// Until the game runs, or has failed.
fn started(mut e: Emulator) -> Emulator {
    for _ in 0..2000 {
        if *e.progress() != Progress::Starting {
            run(&mut e, 3, &Input::default());
            return e;
        }
        run(&mut e, 1, &Input::default());
    }
    panic!("still starting");
}

fn run(e: &mut Emulator, frames: u32, input: &Input) -> Vec<[i16; 2]> {
    let mut sound = Vec::new();
    for _ in 0..frames {
        e.run_frame(input, &mut sound);
    }
    sound
}

fn picture(e: &Emulator) -> Vec<Vec<u32>> {
    let v = e.video();
    let line = |y| {
        let mut line = vec![0; v.width];
        e.line(y, &mut line);
        line
    };
    (0..v.height).map(line).collect()
}

/// A letter of the 40 x 25 on the C64's screen, `at` from the first.
fn letter(e: &Emulator, at: usize) -> Vec<Vec<u32>> {
    picture(e)[35 + at / 40 * 8..][..8].iter().map(|l| l[32 + at % 40 * 8..][..8].to_vec()).collect()
}

/// A program at `start` that turns the border white and stops.
fn white_border(start: u16) -> Vec<u8> {
    let [low, high] = start.to_le_bytes();
    // LDA #1, STA $D020, JMP to itself.
    let [stop_low, stop_high] = (start + 5).to_le_bytes();
    vec![low, high, 0xa9, 1, 0x8d, 0x20, 0xd0, 0x4c, stop_low, stop_high]
}

#[test]
fn programs_start_by_themselves() {
    let mut e = load("Border.PRG", &white_border(0xc000));
    assert_eq!(*e.progress(), Progress::Starting);
    run(&mut e, 1, &Input::default());
    assert_ne!(picture(&e)[0][0], 0xff_ffff);
    let e = started(e);
    assert_eq!(*e.progress(), Progress::Running);
    assert_eq!(picture(&e)[0][0], 0xff_ffff);

    // One that BASIC runs: PROBE's border is white as long as nobody fires.
    assert_eq!(picture(&started(load("probe.prg", PROBE)))[0][0], 0xff_ffff);
}

#[test]
fn disks_start_by_themselves() {
    let e = started(load("probe.d64", &image(3000)));
    assert_eq!(*e.progress(), Progress::Running);
    assert_eq!(picture(&e)[0][0], 0xff_ffff);

    let empty = badline_core::media::d64::build("EMPTY", b"LB", &[]).unwrap();
    assert_eq!(*started(load("empty.d64", &empty)).progress(), Progress::Failed("?FILE NOT FOUND  ERROR".into()));
}

#[test]
fn cartridges_start_by_themselves() {
    // In the KERNAL's place, so that the processor begins in it.
    let mut data = white_border(0xe000)[2..].to_vec();
    data.resize(0x2000, 0);
    data[0x1ffc..0x1ffe].copy_from_slice(&0xe000u16.to_le_bytes());
    let chips = vec![Chip { kind: ChipKind::Rom, bank: 0, load: 0xe000, data }];
    let crt = Crt { version: 0x100, hw_type: 0, hw_subtype: 0, exrom: true, game: false, name: "TEST".into(), chips };
    let mut e = load("test.crt", &crt.to_bytes());
    assert_eq!(*e.progress(), Progress::Running);
    run(&mut e, 3, &Input::default());
    assert_eq!(picture(&e)[0][0], 0xff_ffff);
}

#[test]
fn joysticks_and_keys_arrive() {
    let mut e = started(load("probe.prg", PROBE));
    // PROBE shows port 2 at 512 and port 1 at 513, the keyboard's columns from 528.
    let still = [512, 513, 528, 529].map(|at| letter(&e, at));
    for button in [Pad::UP, Pad::DOWN, Pad::LEFT, Pad::RIGHT, Pad::FIRE] {
        for player in 0..2 {
            let mut input = Input::default();
            input.pads[player] = button;
            run(&mut e, 3, &input);
            assert_eq!([512, 513].map(|at| letter(&e, at) != still[at - 512]), [player == 0, player == 1], "{button:?}");
            assert_eq!(picture(&e)[0][0] == 0, player == 0 && button == Pad::FIRE);
        }
    }
    let mut input = Input::default();
    input.keys.set(0x04, true); // A: column 1
    run(&mut e, 3, &input);
    assert_eq!([528, 529].map(|at| letter(&e, at)), [still[2].clone(), letter(&e, 529)]);
    assert_ne!(letter(&e, 529), still[3]);
    run(&mut e, 3, &Input::default());
    assert_eq!([512, 513, 528, 529].map(|at| letter(&e, at)), still);
}

#[test]
fn sound_comes_with_each_picture() {
    let mut e = started(load("probe.prg", PROBE));
    let v = e.video();
    assert_eq!((v.width, v.height), (384, 272));
    let hertz = v.clock as f64 / v.ticks as f64;
    assert!((hertz - 50.125).abs() < 0.001);
    let sound = run(&mut e, 100, &Input::default());
    assert!((sound.len() as f64 - RATE as f64 / hertz * 100.0).abs() < 2.0, "{}", sound.len());
    assert!(sound.iter().any(|s| s[0].unsigned_abs() > 1000));
    e.set_sound_rate(0);
    assert!(run(&mut e, 2, &Input::default()).is_empty());
}

#[test]
fn a_state_goes_on_exactly() {
    let fire = Input { pads: [Pad::FIRE | Pad::LEFT, Pad::UP], ..Default::default() };
    // Also in the middle of starting: while the disk is loading.
    for (name, data, before) in [("probe.prg", PROBE.to_vec(), 40), ("probe.d64", image(3000), 100), ("probe.d64", image(3000), 600)] {
        let mut e = load(name, &data);
        run(&mut e, before, &fire);
        let progress = e.progress().clone();
        let state = e.save_state();
        let sound = run(&mut e, 500, &fire);
        let after = (picture(&e), e.progress().clone());

        // In the same machine, and in one that has just been switched on.
        for mut other in [e, load(name, &data)] {
            other.load_state(&state).unwrap();
            assert_eq!(*other.progress(), progress);
            assert!(other.save_state() == state);
            assert!(run(&mut other, 500, &fire) == sound, "{name} {before}");
            assert!((picture(&other), other.progress().clone()) == after, "{name} {before}");
        }
    }
}

#[test]
fn a_state_goes_on_while_the_disk_is_written() {
    let image = image(3000);
    let mut e = started(load("probe.d64", &image));
    let mut write = Input::default();
    write.keys.set(0x1a, true);
    for at in 0..40 {
        run(&mut e, 3, &write);
        let mut alone = e.clone();
        let state = e.save_state();
        assert!(state.len() < 200_000, "{}", state.len());
        let mut other = load("probe.d64", &image);
        other.load_state(&state).unwrap();
        let sound = run(&mut alone, 60, &write);
        for mut m in [e.clone(), other] {
            assert!(run(&mut m, 60, &write) == sound, "{at}");
            assert!(picture(&m) == picture(&alone), "{at}");
            assert!(m.save_changes() == alone.clone().save_changes(), "{at}");
        }
    }
    let state = e.save_state();
    let changes = Emulator::changes_in(System::C64, &state).expect("was written");
    assert_eq!(Some(changes), e.save_changes().as_deref());
    assert_eq!(Emulator::changes_in(System::C64, &load("probe.prg", PROBE).save_state()), None);
}

#[test]
fn bad_states_change_nothing() {
    let mut e = started(load("probe.prg", PROBE));
    let state = e.save_state();
    let mut damaged = state.clone();
    damaged[state.len() / 2] ^= 1;
    let foreign = load("other.prg", &white_border(0xc000)).save_state();
    for bad in [&[][..], &state[..10], &state[..state.len() - 1], &damaged, &foreign] {
        assert_eq!(e.load_state(bad), Err(Error::State));
        assert!(e.save_state() == state);
    }
    // Numbers that no machine has: it would compute for minutes, or look beside its tables.
    const CORE: usize = 20 + 15;
    let with = |change: fn(&mut C64)| {
        let mut core = C64::from_state(&state[CORE..]).unwrap();
        change(&mut core);
        let mut bad = [&state[..CORE], &core.save_state()].concat();
        let check = sum(&bad[20..]);
        bad[12..20].copy_from_slice(&check.to_le_bytes());
        bad
    };
    assert_eq!(e.load_state(&with(|_| {})), Ok(()));
    let changes: [fn(&mut C64); 4] = [|c| c.cpu.cycles += 1 << 36, |c| c.bus.vic.cycle = 0, |c| c.bus.vic.cycle = 200, |c| c.bus.vic.line = 400];
    for change in changes {
        assert_eq!(e.load_state(&with(change)), Err(Error::State));
        assert!(e.save_state() == state);
    }
}

#[test]
fn a_copy_runs_ahead_alone() {
    let mut e = started(load("probe.d64", &image(3000)));
    let input = Input { pads: [Pad::RIGHT, Pad::default()], ..Default::default() };
    let before = e.save_state();
    let ahead = e.ahead(2, &input);
    assert!(e.save_state() == before);
    run(&mut e, 2, &input);
    assert!(picture(&ahead) == picture(&e));
}

#[test]
fn missing_roms_are_named() {
    let names = |roms: &Roms, game| roms.missing(System::C64, game).iter().map(|r| r.name).collect::<Vec<_>>();
    let mut some = Roms::default();
    assert_eq!(names(&some, "a.d64"), ["BASIC", "KERNAL", "character set", "1541 DOS"]);
    assert_eq!(names(&some, "a.prg"), ["BASIC", "KERNAL", "character set"]);
    assert!(!some.add("kernal.rom", &KERNAL[1..]), "wrong size");
    assert!(!some.add("something.rom", KERNAL));
    assert!(some.add("roms/KERNAL.901227-03.BIN", KERNAL));
    assert!(!some.add("kernal.rom", KERNAL), "there is one");
    assert_eq!(names(&some, "a.prg"), ["BASIC", "character set"]);
    let error = Emulator::load(System::C64, "a.prg", PROBE, &some, RATE, None).err().unwrap();
    assert_eq!(error.to_string(), "missing: BASIC (basic.rom), character set (chargen.rom)");

    for (name, data) in [("basic", &[0; 0x2000][..]), ("chargen", &[0; 0x1000])] {
        assert!(some.add(name, data));
    }
    assert!(Emulator::load(System::C64, "a.prg", PROBE, &some, RATE, None).is_ok());
    assert!(matches!(Emulator::load(System::C64, "a.d64", &image(300), &some, RATE, None), Err(Error::Roms(r)) if r.len() == 1));
    assert!(some.add("DOS1541.ROM", DOS));
    assert!(Emulator::load(System::C64, "a.d64", &image(300), &some, RATE, None).is_ok());
}

#[test]
fn games_are_told_by_their_ending() {
    for (name, system) in [("A.D64", Some(System::C64)), ("a.b.prg", Some(System::C64)), ("a.crt", Some(System::C64)), ("a.nes", None), ("prg", None)] {
        assert_eq!(System::of_file(name), system, "{name}");
    }
    let load = |name, data| Emulator::load(System::C64, name, data, &roms(), RATE, None).err();
    assert_eq!(load("a.nes", PROBE), Some(Error::Ending));
    for (name, data) in [("a.d64", PROBE), ("a.crt", PROBE), ("a.prg", &[1, 8]), ("a.prg", &[0xff, 0xff, 1, 2])] {
        assert!(matches!(load(name, data), Some(Error::Game(_))), "{name}");
    }
}

#[test]
fn writes_stay_apart_from_the_image() {
    let image = image(3000);
    let mut e = started(load("probe.d64", &image));
    assert_eq!(e.save_changes(), None);

    // PROBE writes to track 20.
    let mut write = Input::default();
    write.keys.set(0x1a, true);
    run(&mut e, 200, &write);
    let changes = e.save_changes().expect("was written");
    assert!(changes.len() > 1000 && changes.len() < 100_000, "{}", changes.len());
    assert_eq!(e.save_changes(), None);

    // They come back, and everything that is written later with them.
    let again = |changes: Option<&[u8]>| Emulator::load(System::C64, "probe.d64", &image, &roms(), RATE, changes);
    let on_disk = |mut e: Emulator| {
        let state = e.save_state();
        e.load_state(&state).unwrap();
        e.save_changes().expect("after a state nobody knows")
    };
    assert!(on_disk(again(Some(&changes)).unwrap()) == changes);
    let none = on_disk(again(None).unwrap());
    assert!(none.len() < 100);
    assert!(on_disk(again(Some(&none)).unwrap()) == none);
    assert_eq!(*started(again(Some(&changes)).unwrap()).progress(), Progress::Running);

    let mut damaged = changes.clone();
    *damaged.last_mut().unwrap() ^= 1;
    // More than there is memory for, if it were true.
    let mut large = changes.clone();
    large[4..8].copy_from_slice(&33_000_000u32.to_le_bytes());
    for bad in [&damaged[..], &large, &changes[..20], &[]] {
        assert_eq!(again(Some(bad)).err(), Some(Error::Changes));
    }
    let other = luneo_beam_emu_check::image(3001);
    assert_eq!(Emulator::load(System::C64, "probe.d64", &other, &roms(), RATE, Some(&changes)).err(), Some(Error::Changes));
}

#[test]
fn every_disk_keeps_what_was_written_to_it() {
    let images = [luneo_beam_emu_check::image(3000), luneo_beam_emu_check::image(5000)];
    let disks = images.each_ref().map(|d| &d[..]);
    let load = |changes: Option<&[u8]>| Emulator::load_game(System::C64, &Game { name: "a.d64", disks: &disks, first: 0, options: &[] }, &roms(), RATE, changes).unwrap();
    let size = |e: &mut Emulator| loop {
        if let std::task::Poll::Ready(list) = e.inside().list("disk") {
            break list.unwrap()[0].size;
        }
    };
    let mut write = Input::default();
    write.keys.set(0x1a, true);
    let mut e = started(load(None));
    e.save_changes();
    assert_eq!(size(&mut e), 3000);
    run(&mut e, 200, &write);
    assert!(e.insert(0, Some(1)));
    assert_eq!(size(&mut e), 5000);
    let first = e.save_changes().expect("the disk that is out has something new");
    assert!(first.len() > 1000);
    // The new one takes a while to be there, and until then nobody knows.
    run(&mut e, 200, &Input::default());
    e.save_changes();
    assert_eq!(e.save_changes(), None);
    run(&mut e, 200, &write);
    let both = e.save_changes().expect("written to the second one, too");
    assert!(both.len() > first.len() + 1000, "{} {}", both.len(), first.len());

    // All of it comes back, with either disk in the drive.
    let state = e.save_state();
    assert_eq!(Emulator::changes_in(System::C64, &state), Some(&both[..]));
    let mut other = load(None);
    other.load_state(&state).unwrap();
    assert!(other.save_changes().unwrap() == both && size(&mut other) == 5000);
    assert!(other.insert(0, Some(0)) && size(&mut other) == 3000);
    let mut again = load(Some(&both));
    assert_eq!(size(&mut again), 3000);
    assert!(again.insert(0, Some(1)) && again.save_state().len() > both.len());
    assert!(again.save_changes().unwrap() == both);

    for bad in [&both[..both.len() - 1], &both[..10], &both[..20], b"LBDS"] {
        let game = Game { name: "a.d64", disks: &disks, first: 0, options: &[] };
        assert_eq!(Emulator::load_game(System::C64, &game, &roms(), RATE, Some(bad)).err(), Some(Error::Changes));
    }
}

#[test]
fn can_go_to_another_core() {
    fn sendable<T: Send>() {}
    sendable::<Emulator>();
    sendable::<Roms>();
}

/// The same with Commodore's ROMs, which can't be here: LUNEO_BEAM_ROMS is a directory with them.
#[test]
fn starts_with_the_real_roms() {
    let Some(dir) = std::env::var_os("LUNEO_BEAM_ROMS") else {
        eprintln!("skipped: LUNEO_BEAM_ROMS names no directory with the C64's ROMs");
        return;
    };
    let mut real = Roms::default();
    for file in std::fs::read_dir(dir).unwrap().map(Result::unwrap) {
        real.add(file.file_name().to_str().unwrap(), &std::fs::read(file.path()).unwrap());
    }
    for (name, data) in [("border.prg", white_border(0xc000)), ("probe.prg", PROBE.to_vec()), ("probe.d64", image(20_000))] {
        let mut e = Emulator::load(System::C64, name, &data, &real, RATE, None).unwrap();
        let mut frames = 0;
        while *e.progress() == Progress::Starting {
            run(&mut e, 1, &Input::default());
            frames += 1;
        }
        eprintln!("{name}: {:?} after {frames} pictures", e.progress());
        let e = started(e);
        assert_eq!((e.progress(), picture(&e)[0][0]), (&Progress::Running, 0xff_ffff), "{name}");
    }
}
