//! A running C64 as a folder.

use badline_core::media::d64;
use luneo_beam_emu::{Emulator, Input, Inside, Progress, System};
use luneo_beam_emu_check::{PROBE, image, roms};
use luneo_beam_home::{Answer, Fault, Kind};
use std::task::Poll;

fn wait<T>(mut ask: impl FnMut() -> Answer<T>) -> Result<T, Fault> {
    for _ in 0..200 {
        if let Poll::Ready(done) = ask() {
            return done;
        }
    }
    panic!("no answer");
}

fn run(e: &mut Emulator, frames: u32, input: &Input) {
    (0..frames).for_each(|_| e.run_frame(input, &mut Vec::new()));
}

fn started(data: &[u8]) -> Emulator {
    let mut e = Emulator::load(System::C64, "a.d64", data, &roms(), 0, None).unwrap();
    for _ in 0..3000 {
        if *e.progress() == Progress::Running {
            // Until the drive stands still.
            run(&mut e, 200, &Input::default());
            return e;
        }
        run(&mut e, 1, &Input::default());
    }
    panic!("{:?}", e.progress());
}

fn names(i: &mut Inside, e: &mut Emulator, path: &str) -> Vec<(String, u64)> {
    wait(|| i.list(e, path)).unwrap().into_iter().map(|e| (e.name, e.size)).collect()
}

fn read(i: &mut Inside, e: &mut Emulator, path: &str) -> Vec<u8> {
    let mut out = vec![0; 200_000];
    let n = wait(|| i.read(e, path, 0, &mut out)).unwrap();
    out.truncate(n);
    out
}

fn disk() -> Vec<u8> {
    let file: Vec<u8> = PROBE.iter().copied().chain((PROBE.len()..3000).map(|i| (i * 7) as u8)).collect();
    d64::build("TEST", b"LB", &[("PROBE", &file), ("TWO WORDS", &[1; 254]), ("SAME", b"one"), ("SAME", b"other")]).unwrap()
}

#[test]
fn values_and_memory() {
    let (mut e, mut i) = (started(&disk()), Inside::default());
    let (e, i) = (&mut e, &mut i);
    assert_eq!(names(i, e, "").iter().map(|n| n.0.as_str()).collect::<Vec<_>>(), ["cpu", "disk", "sound", "video", "memory"]);
    for folder in ["cpu", "sound", "video", "disk"] {
        let list = wait(|| i.list(e, folder)).unwrap();
        assert!(list.is_sorted_by_key(|e| e.name.clone()) && list.len() >= 4, "{folder}");
        for entry in list {
            assert_eq!(wait(|| i.entry(e, &format!("{folder}/{}", entry.name))), Ok(entry.clone()));
            assert_eq!(read(i, e, &format!("{folder}/{}", entry.name)).len() as u64, entry.size);
            assert_eq!(entry.kind, if folder == "disk" { Kind::File } else { Kind::Value });
        }
    }
    for (path, text, then) in [
        ("video/border", "2", "2"), ("video/background", "$e\n", "14"), ("sound/volume", " 7 ", "7"), ("sound/filter", "2047", "2047"), ("sound/tone2", "0x1234", "4660"),
        ("sound/resonance", "9", "9"), ("cpu/a", "255", "255"), ("cpu/pc", "$C000", "$c000"), ("VIDEO/Sprites", "129", "129"),
    ] {
        assert_eq!(wait(|| i.write(e, path, 0, text.as_bytes())), Ok(()), "{path}");
        assert_eq!(read(i, e, path), then.as_bytes(), "{path}");
    }
    assert_eq!(wait(|| i.write(e, "video/border", 0, b"16")), Err(Fault::Other("border takes a number from 0 to 15".into())));
    assert_eq!(wait(|| i.write(e, "video/line", 0, b"1")), Err(Fault::ReadOnly));
    assert_eq!(wait(|| i.remove(e, "video/line")), Err(Fault::ReadOnly));
    for path in ["video/nothing", "nothing", "disk/nothing"] {
        assert_eq!(wait(|| i.entry(e, path)), Err(Fault::NotFound), "{path}");
    }
    assert_eq!(wait(|| i.list(e, "memory")), Err(Fault::NotAFolder));
    assert_eq!(wait(|| i.read(e, "video", 0, &mut [0])), Err(Fault::IsAFolder));

    let before = read(i, e, "memory");
    assert_eq!(before.len(), 0x1_0000);
    assert_eq!(&before[0xE000..0xE010], &luneo_beam_emu_check::KERNAL[..16]);
    assert_eq!(before[0xD020] & 15, 2);
    wait(|| i.write(e, "memory", 0x0400, &[1, 2, 3])).unwrap();
    wait(|| i.write(e, "memory", 0xD020, &[5])).unwrap();
    let mut some = [0; 4];
    assert_eq!(wait(|| i.read(e, "memory", 0x0400, &mut some)), Ok(4));
    assert_eq!((some, read(i, e, "video/border")), ([1, 2, 3, before[0x0403]], b"5".to_vec()));
    assert_eq!(wait(|| i.read(e, "memory", 0xFFFE, &mut some)), Ok(2));
    assert_eq!(wait(|| i.read(e, "memory", 0x1_0000, &mut some)), Ok(0));
    assert_eq!(wait(|| i.write(e, "memory", 0xFFFF, &[0, 0])), Err(Fault::Full));
}

#[test]
fn looking_changes_nothing() {
    let mut e = started(&disk());
    let mut other = e.clone();
    let mut i = Inside::default();
    read(&mut i, &mut e, "memory");
    names(&mut i, &mut e, "disk");
    names(&mut i, &mut e, "sound");
    for e in [&mut e, &mut other] {
        e.set_sound_rate(48_000);
    }
    let after = |e: &mut Emulator| {
        let mut sound = Vec::new();
        (0..50).for_each(|_| e.run_frame(&Input::default(), &mut sound));
        sound
    };
    assert!(after(&mut e) == after(&mut other));
    // The states differ in how the sound chip was computed: up to where somebody looked, and then on.
    assert_eq!(read(&mut i, &mut e, "memory"), read(&mut i, &mut other, "memory"));
}

#[test]
fn files_on_the_disk() {
    let image = disk();
    let (mut e, mut i) = (started(&image), Inside::default());
    let (e, i) = (&mut e, &mut i);
    let is = |list: &[(&str, u64)]| list.iter().map(|(n, s)| (n.to_string(), *s)).collect::<Vec<_>>();
    let first = is(&[("probe.prg", 3000), ("same.prg", 3), ("same~2.prg", 5), ("two words.prg", 254)]);
    assert_eq!(names(i, e, "disk"), first);
    assert_eq!((read(i, e, "disk/SAME.PRG"), read(i, e, "disk/same~2.prg")), (b"one".to_vec(), b"other".to_vec()));

    let (free, all) = wait(|| i.room(e, "disk")).unwrap();
    assert_eq!((free / 254, all / 254), (664 - 12 - 3, 664));
    let data: Vec<u8> = (0..5000u32).map(|i| (i * i) as u8).collect();
    wait(|| i.write(e, "disk/scores_1.seq", 0, &data[..1000])).unwrap();
    wait(|| i.write(e, "disk/scores_1.seq", 1000, &data[1000..])).unwrap();
    assert!(read(i, e, "disk/scores_1.seq") == data);
    wait(|| i.remove(e, "disk/same.prg")).unwrap();
    wait(|| i.rename(e, "disk/two words.prg", "disk/three.prg")).unwrap();
    let list = is(&[("probe.prg", 3000), ("same.prg", 5), ("scores_1.seq", 5000), ("three.prg", 254)]);
    assert_eq!(names(i, e, "disk"), list);

    for (path, from, why) in [
        ("disk/a name that is too long.prg", 0, Fault::BadName), ("disk/ä.prg", 0, Fault::BadName), ("disk/a.rel", 0, Fault::BadName), ("disk/new.prg", 5, Fault::NotFound),
        ("disk/three.prg", 255, Fault::Other("a file has no gaps".into())),
    ] {
        assert_eq!(wait(|| i.write(e, path, from, b"x")), Err(why), "{path}");
    }
    assert_eq!(wait(|| i.write(e, "disk/large.prg", 0, &[0; 170_000])), Err(Fault::Full));
    assert_eq!(wait(|| i.rename(e, "disk/three.prg", "disk/probe.prg")), Err(Fault::Exists));
    assert_eq!(names(i, e, "disk"), list);

    // Another one who looks, the state, and the changes to the image all have it; also after the disk is in the drive again.
    let state = e.save_state();
    let changes = e.save_changes().unwrap();
    run(e, 300, &Input::default());
    assert_eq!(names(&mut Inside::default(), e, "disk"), list);
    let mut loaded = Emulator::load(System::C64, "a.d64", &image, &roms(), 0, None).unwrap();
    assert_eq!(names(i, &mut loaded, "disk"), first);
    loaded.load_state(&state).unwrap();
    assert_eq!(names(i, &mut loaded, "disk"), list);
    let mut again = Emulator::load(System::C64, "a.d64", &image, &roms(), 0, Some(&changes)).unwrap();
    assert_eq!(names(i, &mut again, "disk"), list);
    assert!(read(i, &mut again, "disk/scores_1.seq") == data);
    // The drive can still read it.
    for _ in 0..3000 {
        run(&mut again, 1, &Input::default());
        if *again.progress() != Progress::Starting {
            break;
        }
    }
    assert_eq!(*again.progress(), Progress::Running);
}

#[test]
fn what_the_game_writes_is_seen() {
    let (mut e, mut i) = (started(&image(3000)), Inside::default());
    let before = names(&mut i, &mut e, "disk");
    let mut write = Input::default();
    write.keys.set(0x1a, true);
    // PROBE writes to track 20 again and again, where no file is.
    let (mut busy, mut done) = (0, 0);
    for _ in 0..100 {
        run(&mut e, 2, &write);
        assert_eq!(names(&mut i, &mut e, "disk"), before);
        let mut other = e.clone();
        match wait(|| i.write(&mut other, "disk/a.prg", 0, b"x")) {
            Ok(()) => done += 1,
            Err(Fault::Other(why)) if why.contains("drive") => busy += 1,
            Err(why) => panic!("{why}"),
        }
    }
    assert!(busy > 10, "{busy} {done}");
}

#[test]
fn programs_have_no_disk() {
    let mut e = Emulator::load(System::C64, "a.prg", PROBE, &roms(), 0, None).unwrap();
    let mut i = Inside::default();
    assert!(names(&mut i, &mut e, "").iter().all(|n| n.0 != "disk"));
    assert_eq!(wait(|| i.list(&mut e, "disk")), Err(Fault::NotFound));
}

/// The longest step, for guessing how long it takes on the Pi (some six times as long).
#[test]
fn steps_are_short() {
    let (mut e, mut i) = (started(&disk()), Inside::default());
    let (mut longest, data) = (std::time::Duration::ZERO, vec![7; 60_000]);
    loop {
        let start = std::time::Instant::now();
        let done = i.write(&mut e, "disk/x.prg", 0, &data).is_ready();
        longest = longest.max(start.elapsed());
        if done {
            break;
        }
    }
    let start = std::time::Instant::now();
    read(&mut i, &mut e, "memory");
    let memory = start.elapsed();
    // Of the pictures, which take 10 ms at most there, this must stay a small part.
    eprintln!("longest step for the disk {longest:?}, memory {memory:?}");
}
