//! The same disks as an image, as strings of bits and as what a drive heard.

use luneo_beam_emu::{Emulator, Error, Game, Input, System};
use luneo_beam_emu_check::amiga::{Kind, disk, extended, first_extended, ipf, scp};
use luneo_beam_emu_check::ipf::{CAPS, SPS};
use luneo_beam_emu_check::roms;

fn load(name: &str, data: &[u8], options: &[usize], changes: Option<&[u8]>) -> Result<Emulator, Error> {
    Emulator::load_game(System::Amiga, &Game { name, disks: &[data], first: 0, options }, &roms(), 48_000, changes)
}

fn play(e: &mut Emulator, pictures: usize) -> Vec<u32> {
    (0..pictures).for_each(|_| e.run_frame(&Input::default(), &mut Vec::new()));
    let v = e.video();
    let mut all = vec![0; v.width * v.height];
    all.chunks_exact_mut(v.width).enumerate().for_each(|(y, line)| e.line(y, line));
    all
}

const FAST: [usize; 4] = [0, 0, 1, 1];

/// Whether the program runs that is on it: its picture isn't that of the ROM.
#[test]
fn programs_start_from_all_of_them() {
    let plain = disk(Kind::Plain);
    let nothing = play(&mut load("a.adf", &luneo_beam_emu::blank_disk(System::Amiga, None).unwrap(), &[], None).unwrap(), 100);
    for options in [&[][..], &FAST] {
        for (name, data) in [("a.adf", plain.clone()), ("a.adf", extended(&plain)), ("a.adf", first_extended(&plain)), ("a.scp", scp(&plain)), ("a.adf", scp(&plain)), ("a.ipf", ipf(&plain, CAPS)), ("a.ipf", ipf(&plain, SPS))] {
            if data.starts_with(b"UAE--ADF") && !options.is_empty() {
                // The head is between the two marks of a sector then, and our ROM wants to see both.
                continue;
            }
            let mut e = load(name, &data, options, None).unwrap();
            let picture = play(&mut e, 100);
            let first = |p: &[u32]| p.chunks(720).map(|line| line[360]).collect::<Vec<_>>();
            assert!(first(&picture) != first(&nothing), "{name} {options:?} of {} bytes", data.len());
            // The picture moves, and one may be some pictures ahead.
            let mut e = load("a.adf", &plain, options, None).unwrap();
            play(&mut e, 80);
            assert!((0..50).any(|_| play(&mut e, 1) == picture), "{name} {options:?} of {} bytes", data.len());
        }
    }
}

/// What is written to a track of another length is there again, from the changes and from a state.
#[test]
fn long_tracks_are_written() {
    let writes = disk(Kind::Writes);
    for (name, data) in [("a.adf", extended(&writes)), ("a.scp", scp(&writes)), ("a.ipf", ipf(&writes, CAPS)), ("a.ipf", ipf(&writes, SPS))] {
        for options in [&[][..], &FAST] {
            let mut e = load(name, &data, options, None).unwrap();
            assert_eq!(e.save_changes(), None);
            play(&mut e, 200);
            let changes = e.save_changes().expect("it has written");
            let mut again = load(name, &data, options, Some(&changes)).unwrap();
            let state = again.save_state();
            assert_eq!(Emulator::changes_in(System::Amiga, &state), Some(&changes[..]));
            let state = e.save_state();
            let mut other = load(name, &data, options, None).unwrap();
            other.load_state(&state).unwrap();
            assert!(play(&mut e, 50) == play(&mut other, 50) && e.save_state() == other.save_state(), "{name}");
        }
    }
}

#[test]
fn a_person_hears_what_is_wrong() {
    let plain = disk(Kind::Plain);
    let says = |name: &str, data: &[u8]| match load(name, data, &[], None) {
        Err(Error::Game(why)) => why,
        other => panic!("{:?}", other.err()),
    };
    assert_eq!(says("a.adf", &[0; 1000]), "not the size of a disk (1000 bytes)");
    let mut dense = scp(&plain);
    dense[4] = 8;
    assert!(says("a.scp", &dense).starts_with("disks of high density"));
    let bits = extended(&plain);
    assert!(says("a.adf", &bits[..bits.len() - 1]).starts_with("the file is damaged or cut off"));
    assert!(says("a.scp", &scp(&plain)[..5000]).starts_with("the file is damaged or cut off"));
    assert!(says("a.scp", &scp(&[0; 0])).starts_with("there is nothing on this disk"));
    assert!(says("a.ipf", &ipf(&[0; 0], SPS)).starts_with("there is nothing on this disk"));
    let original = ipf(&plain, SPS);
    assert!(says("a.ipf", &original[..original.len() - 1]).starts_with("the file is damaged or cut off"));
    let empty = [&b"UAE-1ADF\0\0\0\x01"[..], &[0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]].concat();
    assert!(says("a.adf", &empty).starts_with("there is nothing on this disk"));
    // Together more than there is memory for.
    let many = vec![&plain[..]; 17];
    let game = Game { name: "a.adf", disks: &many, first: 0, options: &[] };
    assert!(matches!(Emulator::load_game(System::Amiga, &game, &roms(), 48_000, None).err(), Some(Error::Game(why)) if why.contains("memory")));
}
