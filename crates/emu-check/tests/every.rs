//! What every system has to do, whatever it is. A new one gets here with its line in `samples`. `SYSTEM=nes cargo test … --test every` tries only that one.

use luneo_beam_emu::{Alone, Choice, Crew, Emulator, Machine, Error, Game, Input, Job, Mouse, Pad, Progress, System, blank_disk, sum};
use luneo_beam_emu::rewind::{Marked, Ring};
use luneo_beam_emu_check::{roms, samples};
use luneo_beam_home::{Answer, Fault, Kind};
use luneo_beam_proto::Mode;
use std::task::Poll;
use std::time::{Duration, Instant};

const RATE: u32 = 48_000;

/// Whether somebody wants only one: then not everything can be found.
fn is_one() -> bool {
    std::env::var_os("SYSTEM").is_some()
}

/// All but those that aren't built in and get their games in pieces: tests/neogeo.rs and tests/mac.rs have the same for them. And those that are no machines here.
fn systems() -> impl Iterator<Item = System> {
    let only = std::env::var("SYSTEM").ok();
    System::ALL.iter().copied().filter(move |s| !matches!(s, System::NeoGeo | System::Mac | System::Meridian) && !s.is_text() && only.as_deref().is_none_or(|o| s.folder() == o))
}

/// All games of all systems, just loaded, with a name for messages.
fn games() -> impl Iterator<Item = (String, Emulator)> {
    systems().flat_map(|system| {
        let samples = samples(system);
        assert!(!samples.is_empty(), "no game for {system:?}");
        samples.into_iter().map(move |(name, data)| (format!("{system:?} {name}"), load(system, name, &data)))
    })
}

/// Without the noise of its drives: that isn't the machine's, and no state knows how it goes on.
fn load(system: System, name: &str, data: &[u8]) -> Emulator {
    let mut e = Emulator::load(system, name, data, &roms(), RATE, None).unwrap_or_else(|e| panic!("{system:?} {name}: {e}"));
    e.set_drive_sound(0);
    e
}

/// The same, once they run.
fn running() -> impl Iterator<Item = (String, Emulator)> {
    games().map(|(name, mut e)| {
        for _ in 0..3000 {
            if *e.progress() != Progress::Starting {
                break;
            }
            e.run_frame(&Input::default(), &mut Vec::new());
        }
        assert_eq!(*e.progress(), Progress::Running, "{name}");
        (name, e)
    })
}

/// Every button and some keys, all of them within 100 pictures; never the same for long.
fn held(i: u32) -> Input {
    let mut input = Input { pads: [Pad(1 << (i / 4 % 12)), Pad(1 << (i / 3 % 12))], ..Input::default() };
    input.keys.set(0x04 + (i / 2 % 30) as u8, i % 7 < 4);
    input.mouse = Mouse { x: (i % 11) as i16 - 5, y: (i % 5) as i16 - 2, wheel: (i % 7) as i16 - 3, left: i.is_multiple_of(9), right: i.is_multiple_of(13), middle: i.is_multiple_of(17) };
    input
}

fn picture(e: &Emulator) -> Vec<u32> {
    let video = e.video();
    let mut all = vec![0xFFFF_FFFF; video.width * video.height];
    e.whole(&mut all, &luneo_beam_emu::Alone);
    all
}

/// A sum of all pictures with their sizes, and of the sound.
fn play(e: &mut Emulator, pictures: std::ops::Range<u32>) -> u64 {
    let (mut sound, mut bytes) = (Vec::new(), Vec::new());
    for i in pictures {
        e.run_frame(&held(i), &mut sound);
        let video = e.video();
        bytes.extend([video.width as u32, video.height as u32, video.clock, video.ticks, sum(&picture(e).iter().flat_map(|p| p.to_le_bytes()).collect::<Vec<_>>()) as u32]);
    }
    let sound = sound.iter().flatten().flat_map(|s| s.to_le_bytes());
    sum(&bytes.iter().flat_map(|n| n.to_le_bytes()).chain(sound).collect::<Vec<_>>())
}

#[test]
fn pictures_fit_the_receiver() {
    for (name, mut e) in games() {
        for i in 0..150 {
            e.run_frame(&held(i), &mut Vec::new());
            let video = e.video();
            // What the graphics chip's memory has room for (crates/gpu), and the display is a TV set.
            assert!((128..=768).contains(&video.width) && (128..=576).contains(&video.height), "{name}: {video:?}");
            let rate = video.clock as f64 / video.ticks as f64;
            assert!((49.0..62.0).contains(&rate), "{name}: {rate} Hz");
            if i % 10 == 0 {
                assert!(picture(&e).iter().all(|p| p >> 24 == 0), "{name}: not 0x00RRGGBB, or not all of a line written");
            }
        }
    }
}

/// The list of modes and the settings know them before a game was ever started. An app may take one of the modes that are there anyway.
#[test]
fn its_picture_is_in_the_list_of_systems() {
    for (name, e) in running() {
        let v = e.video();
        // One that names a mode of the general ones has just that size and rate.
        if let Some(mode) = e.screen() {
            let mode = Mode::from_name(mode).unwrap_or_else(|| panic!("{name}: no mode {mode}"));
            assert_eq!((mode.width(), mode.height()), (v.width, v.height), "{name}");
            let period = v.ticks as i64 * 1_000_000_000 / v.clock as i64;
            assert!((mode.period_ns() as i64 - period).abs() < 1000, "{name}: {period} ns, not {}", mode.period_ns());
            continue;
        }
        let known = e.system().about().pictures.iter().any(|p| (p.width as usize, p.height as usize, p.clock, p.ticks) == (v.width, v.height, v.clock, v.ticks));
        assert!(known, "{name}: {v:?}");
    }
}

#[test]
fn sound_has_the_length_of_the_pictures() {
    for (name, mut e) in running() {
        for rate in [48_000, 44_100, 47_900] {
            e.set_sound_rate(rate);
            let (mut sound, mut wanted) = (Vec::new(), 0.0);
            for i in 0..200 {
                let before = sound.len();
                e.run_frame(&held(i), &mut sound);
                let video = e.video();
                let now = rate as f64 * video.ticks as f64 / video.clock as f64;
                wanted += now;
                // Each has its own: what comes late is a gap.
                assert!(((sound.len() - before) as f64 - now).abs() < now * 0.05, "{name}: {} samples, not {now}", sound.len() - before);
            }
            assert!((sound.len() as f64 - wanted).abs() < 8.0 + wanted * 0.0005, "{name}: {} samples at {rate}, not {wanted}", sound.len());
        }
        e.set_sound_rate(0);
        let mut sound = vec![[1, 2]];
        e.run_frame(&Input::default(), &mut sound);
        assert_eq!(sound, [[1, 2]], "{name}: sound at rate 0");
        e.set_sound_rate(RATE);
        e.run_frame(&Input::default(), &mut sound);
        assert!(sound.len() > 100 && sound[0] == [1, 2], "{name}: sound isn't appended");
    }
}

#[test]
fn the_same_input_gives_the_same() {
    for ((name, mut one), (_, mut other)) in games().zip(games()) {
        assert_eq!(play(&mut one, 0..150), play(&mut other, 0..150), "{name}");
    }
}

#[test]
fn input_changes_something() {
    for (name, mut e) in running() {
        let mut other = e.clone();
        let mut sound = [Vec::new(), Vec::new()];
        // Not every game listens: it is enough if one of a system does.
        let same = (0..120).all(|i| {
            e.run_frame(&held(i), &mut sound[0]);
            other.run_frame(&Input::default(), &mut sound[1]);
            picture(&e) == picture(&other)
        });
        assert!(!same || sound[0] != sound[1] || name.contains("heavy"), "{name}");
    }
}

#[test]
fn goes_on_from_a_state() {
    for ((name, mut e), (_, mut fresh)) in running().zip(games()) {
        play(&mut e, 0..60);
        let mut without = e.clone();
        let state = e.save_state();
        assert!(state == e.save_state(), "{name}: another state without a picture between");
        let after = play(&mut e, 60..160);
        assert_eq!(after, play(&mut without, 60..160), "{name}: making a state changed something");
        e.load_state(&state).unwrap();
        e.set_sound_rate(RATE);
        assert_eq!(play(&mut e, 60..160), after, "{name}: back in the same machine");
        // As after switching on.
        fresh.load_state(&state).unwrap();
        fresh.set_sound_rate(RATE);
        assert_eq!(play(&mut fresh, 60..160), after, "{name}: in a new one");
    }
}

fn mark(e: &mut Emulator) -> Option<(Vec<u8>, Vec<u16>)> {
    let mut mark = Vec::new();
    e.mark(&mut mark).then(|| (mark, e.memory().map_or(Vec::new(), |m| m.words.to_vec())))
}

/// As the ring does it, but without looking at what was written.
fn back_to(e: &mut Emulator, (mark, words): &(Vec<u8>, Vec<u16>)) -> Result<(), Error> {
    Marked::back_to(e, mark)?;
    if let Some(memory) = e.memory() {
        memory.words.copy_from_slice(words);
        memory.touched.fill(1);
    }
    Ok(())
}

/// As a state, but quick, and only within the same machine.
#[test]
fn goes_back_to_a_mark() {
    let mut able = Vec::new();
    for (name, mut e) in running() {
        play(&mut e, 0..60);
        let mut without = e.clone();
        let Some(first) = mark(&mut e) else { continue };
        able.push(name.clone());
        assert!(mark(&mut e).as_ref() == Some(&first), "{name}: another mark without a picture between");
        let after = play(&mut e, 60..90);
        assert_eq!(after, play(&mut without, 60..90), "{name}: making a mark changed something");
        let second = mark(&mut e).unwrap();
        let state = e.save_state();
        let later = play(&mut e, 90..160);
        for (mark, from, to, want) in [(&second, 90, 160, later), (&first, 60, 90, after), (&second, 90, 160, later), (&first, 60, 90, after)] {
            back_to(&mut e, mark).unwrap();
            e.set_sound_rate(RATE);
            assert_eq!(play(&mut e, from..to), want, "{name}: from picture {from}");
        }
        // It is the machine of then, and nothing else. Ringlet remembers that somebody went back, for its scores.
        mark(&mut e);
        assert!(e.save_state() == state || name.starts_with("Ringlet"), "{name}: another state");
        for size in [0, 1, 8, first.0.len() / 2] {
            assert!(Marked::back_to(&mut e.clone(), &first.0[..size]).is_err(), "{name}: cut off");
        }
    }
    for system in ["C64", "Amiga", "Ringlet"] {
        assert!(is_one() || able.iter().any(|name| name.starts_with(system)), "{able:?}");
    }
}

/// And with the ring, which only looks at the memory that the machine says it has written.
#[test]
fn goes_back_in_the_ring() {
    let mut with_memory = 0;
    for (name, mut e) in running() {
        let (mut ring, mut all) = (Ring::new(32 << 20).unwrap(), Vec::new());
        for i in 0..60 {
            if !ring.mark(1, &mut e) {
                break;
            }
            // In the ring now is what it is.
            let words = mark(&mut e).unwrap().1;
            with_memory += (!words.is_empty()) as u32;
            all.push((words, play(&mut e, 2 * i..2 * i + 2)));
        }
        for (i, (words, after)) in all.iter().enumerate().rev().step_by(7) {
            let gone = ring.back(if i + 1 == all.len() { 0 } else { 7 }, &mut e).unwrap().unwrap();
            assert_eq!(gone, if i + 1 == all.len() { 0 } else { 7 }, "{name}");
            assert!(mark(&mut e).unwrap().1 == *words, "{name}: the memory at mark {i}");
            e.set_sound_rate(RATE);
            assert_eq!(play(&mut e, 2 * i as u32..2 * i as u32 + 2), *after, "{name}: from mark {i}");
        }
    }
    assert!(with_memory > 0 || is_one());
}

/// Whoever looks at pictures of later hears the same as without, drives included, and has the same machine, state and disk after it.
#[test]
fn pictures_ahead_leave_nothing() {
    let mut tried = 0;
    for (name, mut e) in running().filter(|(_, e)| e.system().run_ahead().is_some()) {
        for n in 1..=2 {
            let (mut plain, mut ring, mut other) = (e.clone(), Ring::new(8 << 20).unwrap(), Ring::new(8 << 20).unwrap());
            [&mut e, &mut plain].into_iter().for_each(|e| e.set_drive_sound(3));
            let mut future = Vec::new();
            for i in 0..160 {
                // Long enough the same to see that the picture is the right one.
                let input = held(i / 8 * 8);
                let (mut with, mut without) = (Vec::new(), Vec::new());
                e.set_sound_rate(RATE);
                e.run_frame(&input, &mut with);
                assert!(ring.mark(1, &mut e), "{name}");
                (0..n).for_each(|_| e.run_ahead(&input, &Alone));
                let shown = picture(&e);
                ring.back(0, &mut e).unwrap().unwrap_or_else(|e| panic!("{name}: {e}"));
                plain.set_sound_rate(RATE);
                plain.run_frame(&input, &mut without);
                // Also to be written down does something to a machine: the drive of the C64 looks for its place on the disk again.
                other.mark(1, &mut plain);
                assert!(with == without, "{name}: the sound of picture {i}, {n} ahead");
                if i >= n && (i - n) / 8 == i / 8 {
                    assert!(future[i as usize - n as usize] == picture(&plain), "{name}: picture {i}, {n} ahead");
                }
                future.push(shown);
                if i % 20 == 19 {
                    // In a state there may be the last two pictures, which are of later here until there are new ones.
                    let [with, without] = [&e, &plain].map(|e| {
                        let mut next = e.clone();
                        next.set_sound_rate(RATE);
                        (0..2).for_each(|_| next.run_frame(&input, &mut Vec::new()));
                        next.save_state()
                    });
                    assert!(with == without, "{name}: the state after {i}, {n} ahead");
                    assert!(e.progress() == plain.progress());
                }
                if i % 50 == 49 {
                    assert!(e.save_changes() == plain.save_changes(), "{name}: the disk after {i}, {n} ahead");
                }
            }
        }
        tried += 1;
    }
    assert!(tried > 8 || is_one(), "{tried}");
}

#[test]
fn bad_states_do_no_harm() {
    // Of other games, and other systems.
    let states: Vec<_> = running().map(|(name, mut e)| (name, e.save_state())).collect();
    for (name, mut e) in running() {
        play(&mut e, 0..20);
        let mut other = e.clone();
        let state = e.save_state();
        let mut refuse = |bad: &[u8], why: &str| assert_eq!(e.load_state(bad), Err(Error::State), "{name}: {why}");
        for (of, state) in states.iter().filter(|(of, _)| *of != name) {
            refuse(state, of);
        }
        for size in [0, 1, 4, 19, 20, 21, state.len() / 2, state.len() - 1] {
            refuse(&state[..size], "cut off");
        }
        refuse(&[&state[..], &[0]].concat(), "too long");
        for at in (0..state.len()).step_by(state.len() / 60 + 1).chain(0..40.min(state.len())) {
            let mut bad = state.clone();
            bad[at] ^= 0x10;
            refuse(&bad, "damaged");
        }
        assert_eq!(play(&mut e, 20..60), play(&mut other, 20..60), "{name}: not as before");
    }
}

#[test]
fn copies_go_their_own_way() {
    for (name, mut e) in running() {
        play(&mut e, 0..10);
        let (mut copy, mut alone) = (e.clone(), e.clone());
        assert!(copy.system() == e.system() && picture(&copy) == picture(&e), "{name}");
        play(&mut copy, 50..90);
        let ahead = picture(&e.ahead(2, &held(10)));
        assert_eq!(play(&mut e, 10..60), play(&mut alone, 10..60), "{name}: disturbed by its copies");
        drop(e);
        play(&mut copy, 0..5);
        assert!(ahead.len() > 1000, "{name}");
    }
}

fn wait<T>(mut ask: impl FnMut() -> Answer<T>) -> Result<T, Fault> {
    for _ in 0..1000 {
        if let Poll::Ready(done) = ask() {
            return done;
        }
    }
    panic!("no answer");
}

#[test]
fn everything_inside_can_be_read() {
    for (name, mut e) in running() {
        let mut before = e.clone();
        let mut folders = vec![String::new()];
        let mut files = 0;
        while let Some(folder) = folders.pop() {
            let list = wait(|| e.inside().list(&folder)).unwrap_or_else(|why| panic!("{name} /{folder}: {why:?}"));
            let key = |i: usize| (list[i].kind != Kind::Folder, list[i].name.to_lowercase());
            assert!((1..list.len()).all(|i| key(i - 1) < key(i)), "{name} /{folder}: not in order");
            for entry in list {
                // It belongs to the shell.
                assert!(entry.name != "states" && !entry.name.contains('/') && !entry.name.is_empty());
                let path = if folder.is_empty() { entry.name.clone() } else { format!("{folder}/{}", entry.name) };
                assert_eq!(wait(|| e.inside().entry(&path)), Ok(entry.clone()), "{name} {path}");
                if entry.kind == Kind::Folder {
                    assert_eq!(wait(|| e.inside().read(&path, 0, &mut [0])), Err(Fault::IsAFolder), "{name} {path}");
                    folders.push(path);
                    continue;
                }
                let mut data = vec![0; entry.size as usize + 1];
                assert_eq!(wait(|| e.inside().read(&path, 0, &mut data)), Ok(entry.size as usize), "{name} {path}");
                assert_eq!(wait(|| e.inside().read(&path, entry.size, &mut data)), Ok(0), "{name} {path}");
                assert_eq!(wait(|| e.inside().list(&path)), Err(Fault::NotAFolder), "{name} {path}");
                files += 1;
                if entry.kind == Kind::Value {
                    let text = String::from_utf8(data[..entry.size as usize].to_vec()).unwrap();
                    assert!(wait(|| e.inside().write(&path, 0, b"nonsense")).is_err(), "{name} {path}");
                    assert!(wait(|| e.inside().write(&path, 0, b"99999999")).is_err(), "{name} {path}");
                    // What it says it also takes. In a copy: a chip may do something then.
                    let mut other = e.clone();
                    match wait(|| other.inside().write(&path, 0, text.as_bytes())) {
                        Ok(()) | Err(Fault::ReadOnly) => {}
                        Err(why) => panic!("{name} {path}: {why:?}"),
                    }
                }
            }
        }
        assert!(files > 1, "{name}: only {files}");
        for path in ["nothing", "nothing/at/all"] {
            assert_eq!(wait(|| e.inside().entry(path)), Err(Fault::NotFound), "{name} {path}");
            assert!(wait(|| e.inside().write(path, 0, b"1")).is_err() && wait(|| e.inside().remove(path)).is_err(), "{name} {path}");
        }
        let (free, all) = wait(|| e.inside().room("")).unwrap();
        assert!(free <= all, "{name}");
        // The sound may be rounded elsewhere.
        for i in 0..30 {
            e.run_frame(&held(i), &mut Vec::new());
            before.run_frame(&held(i), &mut Vec::new());
            assert!(picture(&e) == picture(&before), "{name}: looking changed something");
        }
    }
}

#[test]
fn what_a_game_writes_is_kept_where_there_is_a_disk() {
    for system in systems() {
        for (name, data) in samples(system) {
            let mut e = load(system, name, &data);
            let state = e.save_state();
            e.load_state(&state).unwrap();
            assert_eq!(e.save_changes().is_some(), e.has_disk(), "{system:?} {name}: after a state nobody knows");
            let changes = Emulator::changes_in(system, &state);
            assert_eq!(changes.is_some(), e.has_disk(), "{system:?} {name}");
            assert!(Emulator::load(system, name, &data, &roms(), RATE, changes).is_ok(), "{system:?} {name}");
            assert_eq!(Emulator::changes_in(system, b"nonsense"), None);
            // A damaged one is told, and not used.
            if e.has_disk() {
                assert_eq!(Emulator::load(system, name, &data, &roms(), RATE, Some(b"nonsense")).err(), Some(Error::Changes));
            }
        }
    }
}

/// A track of its own, on the disk, in a state and after switching off, also with a disk that turns at once.
#[test]
fn the_amiga_writes_to_a_disk() {
    let (_, data) = samples(System::Amiga).into_iter().find(|(name, _)| *name == "writes.adf").unwrap();
    let start = |changes: Option<&[u8]>| Emulator::load(System::Amiga, "writes.adf", &data, &roms(), RATE, changes).unwrap();
    for fast in [false, true] {
        let mut e = start(None);
        if fast {
            assert_eq!(e.inside().write("drive/fast", 0, b"1"), Poll::Ready(Ok(())));
        }
        assert_eq!(e.save_changes(), None);
        play(&mut e, 0..150);
        let changes = e.save_changes().expect("it has written");
        assert_eq!(e.save_changes(), None, "only once");
        // One track of 11 sectors, not a raw one.
        assert!((200..5000).contains(&changes.len()), "{} bytes", changes.len());
        let mut again = start(Some(&changes));
        let state = again.save_state();
        assert_eq!(Emulator::changes_in(System::Amiga, &state), Some(&changes[..]));
        assert_eq!(Emulator::changes_in(System::Amiga, &e.save_state()), Some(&changes[..]));
    }
}

/// Every value of every setting, and what they do together: the machine runs and takes its own states.
#[test]
fn settings_make_another_machine() {
    let mut tried = 0;
    for system in systems() {
        let options = system.options();
        let (name, data) = &samples(system)[0];
        let start = |set: &[usize]| {
            let game = Game { name, disks: &[data], first: 0, options: set };
            Emulator::load_game(system, &game, &roms(), RATE, None).unwrap_or_else(|e| panic!("{name} {set:?}: {e}"))
        };
        let standard: Vec<usize> = system.standard().collect();
        assert!(start(&[]).save_state() == start(&standard).save_state(), "{name}: nothing said isn't the standard");
        // Its whole machines: only words that there are, all the same options, and the usual one first.
        for (n, machine) in system.machines().iter().enumerate() {
            let places: Vec<_> = machine.places(options.iter()).collect();
            assert!(places.len() == machine.sets.len() && machine.sets.iter().zip(system.machines()[0].sets).all(|(a, b)| a.0 == b.0), "{}", machine.name);
            assert!(n > 0 || places.iter().all(|(i, value)| standard[*i] == *value), "{}", machine.name);
            let mut set = standard.clone();
            places.iter().for_each(|(i, value)| set[*i] = *value);
            start(&set);
        }
        // What can't be is as usual.
        assert!(start(&vec![usize::MAX; options.len()]).save_state() == start(&standard).save_state(), "{name}");
        let mut all = vec![vec![]];
        if options.iter().map(|o| o.values.len()).product::<usize>() > 100 {
            // Too many: one other than usual at a time.
            all = options.iter().enumerate().flat_map(|(i, o)| (0..o.values.len()).map(move |v| (i, v))).map(|(i, v)| standard.iter().enumerate().map(|(at, s)| if at == i { v } else { *s }).collect()).collect();
        } else {
            for option in options {
                all = all.iter().flat_map(|set: &Vec<usize>| (0..option.values.len()).map(move |v| [&set[..], &[v]].concat())).collect();
            }
        }
        for set in all.iter().filter(|_| !options.is_empty()) {
            let mut e = start(set);
            // Those that can be set within: what was said holds, and can be said to one that runs.
            let mut other = start(&standard);
            for (i, value) in set.iter().enumerate().filter(|(i, _)| system.is_for_files() || e.option(*i).is_some()) {
                assert_eq!(e.option(i), Some(*value), "{name} {set:?}");
                other.set_option(i, *value);
                assert_eq!(other.option(i), Some(*value), "{name} {set:?}");
            }
            assert_eq!(e.option(options.len()), None, "{name}");
            e.set_drive_sound(0);
            play(&mut e, 0..30);
            let state = e.save_state();
            let after = play(&mut e, 30..45);
            let mut fresh = start(set);
            fresh.set_drive_sound(0);
            fresh.load_state(&state).unwrap_or_else(|e| panic!("{name} {set:?}: {e}"));
            assert_eq!(play(&mut fresh, 30..45), after, "{name} {set:?}");
            tried += 1;
        }
    }
    assert!(tried > 32 || is_one());
}

fn amiga(disks: &[&[u8]], set: &[(&str, &str)], changes: Option<&[u8]>) -> Emulator {
    let value = |o: &Choice| set.iter().find(|(name, _)| *name == o.name).map_or(o.standard, |(_, v)| o.values.iter().position(|value| value == v).unwrap());
    let options: Vec<usize> = System::Amiga.options().iter().map(value).collect();
    Emulator::load_game(System::Amiga, &Game { name: "a.adf", disks, first: 0, options: &options }, &roms(), RATE, changes).unwrap()
}

/// What was written after a mark is on no disk any more, and what was before still is.
#[test]
fn going_back_takes_back_what_was_written() {
    let (mut tried, mut took_back) = (0, 0);
    for (name, mut e) in running() {
        if !e.has_disk() {
            continue;
        }
        let mut marks = Vec::new();
        for i in 0..40 {
            let Some(mark) = mark(&mut e) else { break };
            let changes = |e: &mut Emulator| Emulator::changes_in(e.system(), &e.save_state()).map(<[u8]>::to_vec);
            marks.push((mark, changes(&mut e)));
            play(&mut e, 10 * i..10 * i + 10);
        }
        tried += marks.len();
        took_back += marks.windows(2).filter(|m| m[0].1 != m[1].1).count();
        for (mark, changes) in marks.iter().rev().chain(&marks) {
            back_to(&mut e, mark).unwrap();
            assert!(Emulator::changes_in(e.system(), &e.save_state()) == changes.as_deref(), "{name}");
        }
    }
    assert!(tried > 0 && took_back > 0, "{tried} {took_back}");
}

#[test]
fn an_amigas_state_is_of_one_machine() {
    let (_, data) = &samples(System::Amiga)[0];
    let disks = [&data[..]];
    let state = amiga(&disks, &[], None).save_state();
    for set in [("chips", "ecs"), ("chip-memory", "1m"), ("slow-memory", "none"), ("drives", "2")] {
        assert_eq!(amiga(&disks, &[set], None).load_state(&state), Err(Error::State), "{set:?}");
    }
    // Only that the disks are faster now changes nothing in the machine, and it is so afterwards.
    let mut e = amiga(&disks, &[("floppy", "fast")], None);
    e.load_state(&state).unwrap();
    let mut byte = [0];
    assert_eq!((e.inside().read("drive/fast", 0, &mut byte), byte), (Poll::Ready(Ok(1)), *b"1"));
}

/// What is written stays with the disk, in whichever drive it is.
#[test]
fn the_amiga_has_two_drives() {
    let (_, writes) = samples(System::Amiga).into_iter().find(|(name, _)| *name == "writes.adf").unwrap();
    let (_, plain) = &samples(System::Amiga)[0];
    let disks = [&writes[..], plain];
    let two = [("drives", "2")];
    let mut e = amiga(&disks, &two, None);
    assert_eq!((e.drives(), e.disk(0), e.disk(1), e.disk(2)), (2, Some(0), Some(1), None));
    assert_eq!(amiga(&disks[..1], &two, None).disk(1), None, "there is no second one");
    play(&mut e, 0..150);
    let changes = e.save_changes().expect("it has written");
    // To the other drive: the first one is empty then.
    assert!(e.insert(1, Some(0)) && !e.insert(2, None) && !e.insert(0, Some(2)));
    assert_eq!((e.disk(0), e.disk(1)), (None, Some(0)));
    let on_its_way = e.save_state();
    play(&mut e, 0..60);
    let there = e.save_state();
    assert!(e.insert(1, None));
    let out = e.save_state();
    for (state, inside) in [(on_its_way, Some(0)), (there, Some(0)), (out, None)] {
        assert_eq!(Emulator::changes_in(System::Amiga, &state), Some(&changes[..]));
        let mut fresh = amiga(&disks, &two, None);
        fresh.load_state(&state).unwrap();
        assert_eq!((fresh.disk(0), fresh.disk(1)), (None, inside));
        assert!(fresh.save_state() == state);
    }
}

/// Every job on a thread of its own, and the later ones first.
struct Threads;

impl Crew for Threads {
    fn hands(&self) -> usize {
        4
    }

    fn work(&self, jobs: &mut [Job]) {
        std::thread::scope(|s| jobs.iter_mut().rev().for_each(|job| _ = s.spawn(job)));
    }
}

#[test]
fn a_crew_changes_nothing() {
    for ((name, mut one), (_, mut other)) in games().zip(games()) {
        let mut sound = [Vec::new(), Vec::new()];
        for i in 0..100 {
            one.run_frame(&held(i), &mut sound[0]);
            other.run_frame_with(&held(i), &mut sound[1], &Threads);
            assert!(picture(&one) == picture(&other), "{name}: picture {i}");
        }
        assert!(sound[0] == sound[1] && one.save_state() == other.save_state(), "{name}");
    }
}

/// Two games of a system that has disks are taken for two disks of one.
#[test]
fn disks_can_be_changed() {
    let mut tried = 0;
    for system in systems() {
        for ending in system.endings().iter().filter(|e| e.disk) {
            let all: Vec<_> = samples(system).into_iter().filter(|(name, _)| name.to_uppercase().ends_with(ending.name)).collect();
            let name = format!("a.{}", ending.name);
            // One that is changed in some place is another disk.
            let mut last = all.last().expect("a game with this ending").1.clone();
            let n = last.len();
            // An original has sums over everything, but may have more records.
            if ending.name == "IPF" { last.extend(luneo_beam_emu_check::ipf::record(b"NOTE", &[1])) } else { last[n - 1] ^= 1 }
            let disks = [&all[0].1[..], &last];
            let start = |disks: &[&[u8]], first, changes| Emulator::load_game(system, &Game { name: &name, disks, first, options: &[] }, &roms(), RATE, changes).unwrap();
            let mut e = start(&disks, 0, None);
            assert_eq!(e.disk(0), Some(0), "{name}");
            e.run_frame(&held(1), &mut Vec::new());
            assert!(e.insert(0, Some(1)) && e.disk(0) == Some(1), "{name}");
            assert!(!e.insert(0, Some(2)) && e.disk(0) == Some(1), "{name}: there is no third one");
            (0..30).for_each(|i| e.run_frame(&held(i), &mut Vec::new()));
            // Of more than one drive each has its own, and no disk is in two of them.
            for drive in 1..e.drives() {
                assert!(e.insert(drive, Some(0)) && (e.disk(0), e.disk(drive)) == (Some(1), Some(0)), "{name}");
                assert!(e.insert(drive, None) && e.disk(drive).is_none(), "{name}");
            }
            let none = e.drives();
            assert!(!e.insert(none, Some(0)), "{name}: no such drive");
            // A state knows which one is in the drive, and goes on the same way.
            let state = e.save_state();
            let mut other = start(&disks, 0, None);
            other.load_state(&state).unwrap();
            assert_eq!(other.disk(0), Some(1), "{name}");
            [&mut e, &mut other].into_iter().for_each(|e| e.set_drive_sound(0));
            assert_eq!(play(&mut other, 30..60), play(&mut e, 30..60), "{name}");
            // So does a mark: with it the disk of then is in the drive again, whatever was put there since.
            if let Some(there) = mark(&mut e) {
                let after = play(&mut e, 60..90);
                assert!(e.insert(0, Some(0)), "{name}");
                (0..70).for_each(|i| e.run_frame(&held(i), &mut Vec::new()));
                assert!(mark(&mut e).unwrap() != there);
                back_to(&mut e, &there).unwrap();
                e.set_sound_rate(RATE);
                assert_eq!((e.disk(0), play(&mut e, 60..90)), (Some(1), after), "{name}: back to a mark before the disk was changed");
            }
            // What is on them outlives the state, and it begins with the first one.
            if e.has_disk() {
                assert_eq!(start(&disks, 0, Emulator::changes_in(system, &state)).disk(0), Some(0), "{name}");
            }
            // A state from before the second disk was there.
            let alone = start(&disks[..1], 0, None).save_state();
            other.load_state(&alone).unwrap();
            assert_eq!(other.disk(0), Some(0), "{name}: a state of the first disk alone");
            assert!(start(&disks, 1, None).disk(0) == Some(1), "{name}");
            tried += 1;
        }
    }
    assert!(tried > 1 || is_one());
}

#[test]
fn empty_disks_go_into_the_drive() {
    for system in systems() {
        for name in [None, Some("Mine"), Some(""), Some("\u{1f4be}/:*\"\0 a name that is much too long for every system there is")] {
            let Some(disk) = blank_disk(system, name) else { continue };
            let ending = system.endings().iter().find(|e| e.disk).expect("a kind of disk").name;
            let mut e = load(system, &format!("a.{ending}"), &disk);
            play(&mut e, 0..50);
        }
    }
    assert!(blank_disk(System::C64, None).is_some() && blank_disk(System::Amiga, None).is_some());
}

#[test]
fn nonsense_is_refused() {
    for system in systems() {
        for ending in system.endings().iter().filter(|e| e.whole) {
            let name = format!("a.{}", ending.name);
            for data in [&[][..], &[0]] {
                assert!(matches!(Emulator::load(system, &name, data, &roms(), RATE, None), Err(Error::Game(_))), "{name} of {} bytes", data.len());
            }
        }
        assert_eq!(Emulator::load(system, "a.nothing", &[0; 100], &roms(), RATE, None).err(), Some(Error::Ending));
    }
}

/// Whoever has disk drives has them heard, and nothing else changes by that.
#[test]
fn drives_are_heard() {
    for system in systems() {
        let Some(option) = system.drive_sound() else { continue };
        let mut heard = 0;
        for (name, data) in samples(system).into_iter().filter(|(name, _)| system.endings().iter().any(|e| e.disk && name.to_uppercase().ends_with(e.name))) {
            let start = |level: usize| {
                let mut set: Vec<usize> = system.standard().collect();
                set[option] = level;
                Emulator::load_game(system, &Game { name, disks: &[&data], first: 0, options: &set }, &roms(), RATE, None).unwrap()
            };
            let last = system.options()[option].values.len() - 1;
            let (mut off, mut soft, mut loud, mut again, mut alone) = (start(1), start(2), start(last), start(last), start(1));
            let (mut unsaid, mut standard, mut same) = (start(0), start(luneo_beam_emu::DRIVE_SOUND_STANDARD + 1), [Vec::new(), Vec::new()]);
            let mut sounds: [Vec<[i16; 2]>; 5] = Default::default();
            // From the start on, where disks are read.
            for i in 0..400 {
                let [a, b, c, d, e] = &mut sounds;
                off.run_frame(&held(i), a);
                soft.run_frame(&held(i), b);
                loud.run_frame(&held(i), c);
                again.run_frame(&held(i), d);
                // The machine itself, without what is around it.
                Machine::run_frame(&mut *alone, &held(i), e);
                unsaid.run_frame(&held(i), &mut same[0]);
                standard.run_frame(&held(i), &mut same[1]);
                if i % 50 == 20 {
                    assert!(picture(&off) == picture(&loud), "{system:?} {name}: other pictures");
                    let ahead = loud.ahead(2, &held(i));
                    assert!(picture(&ahead) == picture(&off.ahead(2, &held(i))), "{system:?} {name}");
                }
            }
            let [a, b, c, d, e] = &sounds;
            assert!(same[0] == same[1] && same[0] != *a, "{system:?} {name}: as long as nothing is said they are as loud as the standard");
            assert!(a == e, "{system:?} {name}: off changes the sound");
            assert!(c == d, "{system:?} {name}: not the same each time");
            let state = off.save_state();
            assert!(state == loud.save_state() && state == alone.save_state(), "{system:?} {name}: it is in the state");
            let louder = |s: &[[i16; 2]]| s.iter().zip(a).map(|(s, a)| (s[0] as i64 - a[0] as i64).pow(2)).sum::<i64>();
            assert!(louder(c) >= 10 * louder(b), "{system:?} {name}: {} and {}", louder(b), louder(c));
            heard += (louder(b) > 0) as usize;
            // At once, and nothing hangs on.
            loud.set_drive_sound(0);
            let mut both = [Vec::new(), Vec::new()];
            (400..450).for_each(|i| [&mut off, &mut loud].into_iter().zip(&mut both).for_each(|(e, s)| e.run_frame(&held(i), s)));
            assert!(both[0] == both[1], "{system:?} {name}: it is off");
        }
        assert!(heard > 0, "{system:?}: its drives say nothing");
    }
}

/// How long a picture takes: `cargo test --release -p luneo-beam-emu-check --test every -- --nocapture time`. The Pi needs some six
/// times as long, and has 16 ms.
#[test]
fn time_per_picture() {
    for (name, mut e) in running() {
        let (mut longest, start) = (Duration::ZERO, Instant::now());
        let mut sound = Vec::new();
        for i in 0..200 {
            let begin = Instant::now();
            e.run_frame(&held(i), &mut sound);
            longest = longest.max(begin.elapsed());
        }
        let each = start.elapsed() / 200;
        let begin = Instant::now();
        let copy = e.clone();
        let copied = begin.elapsed();
        drop(copy);
        let begin = Instant::now();
        let state = e.save_state();
        println!("{name}: {each:?} per picture, longest {longest:?}; copy {copied:?}, state of {} KB {:?}", state.len() >> 10, begin.elapsed());
    }
}
