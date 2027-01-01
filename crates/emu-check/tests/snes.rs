//! The Super Nintendo with a chip in its cartridge, whose program it reads from the card before the game starts.

use luneo_beam_emu::{Core, Emulator, Game, Input, Progress, Roms, System, Told, Wish};
use luneo_beam_emu_check::snes::{CHIP_SAID, PICTURES, chip, chip_program, second};

fn start() -> Emulator {
    with(&chip())
}

fn with(cartridge: &[u8]) -> Emulator {
    let known = |system| (system == System::Snes).then_some(Core::SNES);
    Emulator::load_known(known, System::Snes, &Game { name: "a.sfc", disks: &[cartridge], first: 0, options: &[] }, &Roms::default(), 48_000, None).expect("it starts")
}

fn run(e: &mut Emulator, pictures: usize, program: Option<&[u8]>) {
    for _ in 0..pictures {
        e.run_frame(&Input::default(), &mut Vec::new());
        match e.wants() {
            None => {}
            Some(Wish::Read { file, from, len }) => {
                assert_eq!(file, "/roms/snes/dsp3.rom");
                e.told(&program.map_or(Told::Failed("no such file".into()), |p| Told::Read(p[p.len().min(from as usize)..p.len().min(from as usize + len)].to_vec())));
            }
            Some(wish) => panic!("{wish:?}"),
        }
    }
}

fn word(e: &mut Emulator, at: usize) -> u16 {
    let mut bytes = [0; 2];
    while e.inside().read("memory", at as u64, &mut bytes) != std::task::Poll::Ready(Ok(2)) {}
    u16::from_le_bytes(bytes)
}

#[test]
fn computes_with_its_chip() {
    let program = chip_program();
    let mut e = start();
    assert_eq!(*e.progress(), Progress::Starting);
    run(&mut e, 30, Some(&program));
    assert_eq!(*e.progress(), Progress::Running);
    assert_eq!(word(&mut e, CHIP_SAID), (0x4000 * 0x1234 * 2 >> 16) as u16);

    // A state goes on here, and in one that has yet to read the program.
    let (state, then) = (e.save_state(), word(&mut e, PICTURES));
    run(&mut e, 5, None);
    assert!(word(&mut e, PICTURES) > then);
    e.load_state(&state).unwrap();
    assert_eq!(word(&mut e, PICTURES), then);
    let mut other = start();
    other.load_state(&state).unwrap();
    assert_eq!(other.save_state(), state);
    run(&mut other, 1, Some(&program));
    assert_eq!(*other.progress(), Progress::Running);
    assert_eq!(word(&mut other, PICTURES), then);
}

#[test]
fn says_what_is_missing() {
    for program in [None, Some(&b"too short"[..]), Some(&[])] {
        let mut e = start();
        run(&mut e, 10, program);
        assert_eq!(*e.progress(), Progress::Failed("This cartridge has a chip with a program of its own, which isn't included with Beam: copy it to /roms/snes/dsp3.rom (8192 bytes).".into()));
        assert!(e.save_state().len() < 1 << 20);
    }
}

#[test]
fn two_processors_see_the_same() {
    let mut e = with(&second());
    run(&mut e, 10, None);
    assert_eq!(word(&mut e, CHIP_SAID), (-0x1234 * 0x100 >> 8) as u16);
    let count = word(&mut e, CHIP_SAID + 2);
    run(&mut e, 1, None);
    // 357368 clocks of a picture, 2 for each cycle, 9 of them for a number: inc is 6, a branch 3.
    let more = word(&mut e, CHIP_SAID + 2).wrapping_sub(count);
    assert!((19_700..19_860).contains(&more), "{more}");
    let state = e.save_state();
    run(&mut e, 3, None);
    let later = e.save_state();
    e.load_state(&state).unwrap();
    run(&mut e, 3, None);
    assert!(e.save_state() == later);
}
