use super::kinds::{AMIGA, C1541};
use super::*;
use alloc::{vec, vec::Vec};

const RATE: u32 = 48_000;
const PICTURE: usize = 960;
/// One picture, in ticks.
const TICKS: u32 = 96_000;
type Sound = Vec<[i16; 2]>;

fn noise(level: usize) -> Mixer {
    let mut noise = Mixer::default();
    noise.set_level(level);
    noise.set_rate(RATE);
    noise
}

/// The next picture with one drive: where its head is, and when it moved or hit the stop.
fn next(noise: &mut Mixer, kind: &'static Kind, motor: bool, head: u16, steps: &[u32], bumps: &[u32]) -> Sound {
    let (mut doings, mut sound) = (Doings::default(), vec![[0; 2]; PICTURE]);
    let doing = doings.drive(0, kind, motor, head);
    steps.iter().for_each(|at| doing.step(*at));
    bumps.iter().for_each(|at| doing.bump(*at));
    noise.mix(&mut doings, |_| Some(0), TICKS, &mut sound);
    sound
}

fn loudest(sound: &[[i16; 2]]) -> i32 {
    sound.iter().flatten().map(|s| (*s as i32).abs()).max().unwrap_or(0)
}

#[test]
fn silence_when_nothing_moves() {
    for kind in [&AMIGA, &C1541] {
        let mut n = noise(3);
        assert!((0..50).all(|_| loudest(&next(&mut n, kind, false, 7, &[], &[])) == 0));
        // Again after the motor ran and the head moved, and it takes no time then.
        next(&mut n, kind, true, 8, &[5], &[]);
        (0..50).for_each(|_| _ = next(&mut n, kind, true, 8, &[], &[]));
        assert!(loudest(&next(&mut n, kind, true, 8, &[], &[])) > 50);
        (0..50).for_each(|_| _ = next(&mut n, kind, false, 8, &[], &[]));
        assert_eq!(loudest(&next(&mut n, kind, false, 8, &[], &[])), 0);
    }
}

#[test]
fn a_step_is_heard_when_it_happens() {
    for kind in [&AMIGA, &C1541] {
        for at in [0, 1, 400, 959] {
            let mut n = noise(3);
            next(&mut n, kind, false, 3, &[], &[]);
            let mut sound = next(&mut n, kind, false, 4, &[at as u32 * 100], &[]);
            sound.extend(next(&mut n, kind, false, 4, &[], &[]));
            assert_eq!(loudest(&sound[..at]), 0);
            assert!(loudest(&sound[at..at + 300]) > 1000, "{at}: {}", loudest(&sound[at..at + 300]));
        }
    }
}

#[test]
fn whoever_only_says_where_the_head_is_has_steps_too() {
    let mut n = noise(3);
    next(&mut n, &C1541, false, 10, &[], &[]);
    let mut told = n.clone();
    assert!(next(&mut n, &C1541, false, 11, &[], &[]) == next(&mut told, &C1541, false, 11, &[0], &[]));
    // No more than the drive can do in this time, however far it went.
    let mut n = noise(3);
    next(&mut n, &AMIGA, false, 70, &[], &[]);
    let mut doings = Doings::default();
    doings.drive(0, &AMIGA, false, 0);
    n.mix(&mut doings, |_| Some(0), TICKS, &mut [[0; 2]; PICTURE]);
    assert_eq!(doings.0[0].as_ref().unwrap().hits.len(), 4);
}

#[test]
fn everything_at_once_has_a_limit() {
    for (kind, most) in [(&C1541, [12_000, 17_000, 23_000]), (&AMIGA, [8300, 16_600, 32_768])] {
        for (level, most) in (1..).zip(most) {
            let (mut n, mut all) = (noise(level), Sound::new());
            for i in 0..200u32 {
                let (mut doings, mut sound) = (Doings::default(), vec![[0; 2]; PICTURE]);
                for place in 0..DRIVES {
                    let doing = doings.drive(place, kind, i % 60 < 50, i as u16 * 3);
                    (0..40).for_each(|n| if n % 2 == 0 { doing.step(n * 2400) } else { doing.bump(n * 2400) });
                }
                n.mix(&mut doings, |_| Some(i as usize / 10), TICKS, &mut sound);
                all.extend(sound);
            }
            assert!(loudest(&all) <= most && loudest(&all) > most / 8, "{level}: {}", loudest(&all));
        }
    }
    // Into sound that is as loud as can be: it doesn't wrap around.
    for kind in [&AMIGA, &C1541] {
        let mut n = noise(3);
        let mut sound = vec![[i16::MAX, i16::MIN]; PICTURE];
        for _ in 0..2 {
            let mut doings = Doings::default();
            doings.drive(0, kind, true, 0).bump(0);
            n.mix(&mut doings, |_| None, TICKS, &mut sound);
        }
        assert!(sound.iter().all(|s| s[0] > 0 && s[1] < 0));
    }
}

#[test]
fn the_same_gives_the_same_at_any_rate() {
    for (rate, kind) in [48_000, 47_900, 44_100].into_iter().flat_map(|rate| [(rate, &C1541), (rate, &AMIGA)]) {
        let play = || {
            let mut n = noise(2);
            n.set_rate(rate);
            (0..40).flat_map(|i| next(&mut n, kind, i > 5, i / 3, &[i as u32 * 100][..(i % 3 == 0) as usize], &[])).collect::<Sound>()
        };
        assert!(play() == play() && loudest(&play()) > 100 && loudest(&play()) < 17_000, "{rate}");
    }
}

/// After a state or a stretch without sound it begins with what is so then: no steps from there to here, and no jump.
#[test]
fn it_begins_anew() {
    let mut n = noise(3);
    (0..50).for_each(|_| _ = next(&mut n, &AMIGA, true, 40, &[], &[]));
    n.forget();
    let mut other = n.clone();
    let sound = next(&mut n, &AMIGA, true, 3, &[100, 5000], &[]);
    assert!(sound == next(&mut other, &AMIGA, true, 3, &[], &[]) && loudest(&sound[..20]) < 6000, "{}", loudest(&sound[..20]));
}

/// All of the click, from its beginning, however soon the next one comes.
fn click() -> Vec<i32> {
    let Kind::Click(parts) = &AMIGA else { panic!() };
    (0..parts.click.len as i64).map(|i| parts.click.at(i, false)).collect()
}

/// At the rate of the recordings nothing lies between two samples: what comes out is what is there.
fn plain(level: usize) -> Mixer {
    let mut n = noise(level);
    n.set_rate(click::RATE);
    n
}

#[test]
fn each_step_begins_the_click_anew() {
    let (click, mut n) = (click(), plain(3));
    assert!(click.iter().any(|v| *v > 32_000) && click.iter().all(|v| (-32_768..=32_767).contains(v)));
    next(&mut n, &AMIGA, false, 0, &[], &[]);
    let sound = next(&mut n, &AMIGA, false, 2, &[100 * 100, 500 * 100], &[]);
    for (i, s) in sound.iter().enumerate() {
        let want = if i < 100 { 0 } else if i < 500 { click[i - 100] } else { click[i - 500] };
        assert!((s[0] as i32 - want).abs() <= 2, "{i}: {} and {want}", s[0]);
    }
    // Half and a quarter as loud.
    for (level, part) in [(1, 4), (2, 2)] {
        let mut n = plain(level);
        next(&mut n, &AMIGA, false, 0, &[], &[]);
        let softer = next(&mut n, &AMIGA, false, 2, &[100 * 100, 500 * 100], &[]);
        assert!(softer.iter().zip(&sound).all(|(a, b)| (a[0] as i32 * part - b[0] as i32).abs() <= part));
    }
}

/// The first turn of a disk that went in is another one than those after it, and a motor that has hardly stood needs no start.
#[test]
fn a_motor_snatches_starts_and_turns() {
    let Kind::Click(parts) = &AMIGA else { panic!() };
    let begins = |sound: &Sound, piece: kinds::Piece| (20..200).all(|i| (sound[i][0] as i32 - piece.at(i as i64, false)).abs() <= 2);
    let (mut n, mut disk) = (plain(3), Some(0));
    let mut turn = |motor: bool, pictures: usize, disk: Option<usize>| {
        let all: Vec<Sound> = (0..pictures).map(|_| {
            let (mut doings, mut sound) = (Doings::default(), vec![[0; 2]; PICTURE]);
            doings.drive(0, &AMIGA, motor, 0);
            n.mix(&mut doings, |_| disk, TICKS, &mut sound);
            sound
        }).collect();
        all[0].clone()
    };
    turn(false, 1, disk);
    assert!(begins(&turn(true, 40, disk), parts.snatch));
    turn(false, 50, disk);
    assert!(begins(&turn(true, 40, disk), parts.start));
    turn(false, 5, disk);
    assert!(begins(&turn(true, 40, disk), parts.spin));
    // Another disk.
    disk = Some(1);
    turn(false, 50, disk);
    assert!(begins(&turn(true, 40, disk), parts.snatch));
    // Nothing to take hold of.
    turn(false, 50, None);
    assert!(begins(&turn(true, 40, None), parts.spin));
    // After a state was loaded the disk is no new one.
    n.forget();
    next(&mut n, &AMIGA, false, 0, &[], &[]);
    assert!(begins(&next(&mut n, &AMIGA, true, 0, &[], &[]), parts.start));
}

#[test]
fn all_pieces_are_there() {
    let (Kind::Click(a), Kind::Strike(c)) = (&AMIGA, &C1541) else { panic!() };
    assert!(c.steps.iter().chain([&c.bump, &c.up, &c.run, &c.down]).all(|c| (c.from + c.len) as usize <= RECORDINGS.len()));
    // Read to its end, or this panics.
    assert!([a.click, a.snatch, a.start, a.spin].iter().all(|p| (0..p.len as i64).any(|i| p.at(i, false) != 0) && p.at(p.len as i64, false) == 0));
    assert!(RECORDINGS.len() < 90_000);
    // What comes in goes out as loud.
    assert!(BETWEEN.iter().all(|taps| (taps.iter().map(|t| *t as i32).sum::<i32>() - 32768).abs() < 8));
}

/// A guest that makes far too much sound has no memory left for the same again.
#[test]
fn far_too_much_sound_is_left_alone() {
    let (mut n, mut doings, mut sound) = (noise(3), Doings::default(), vec![[0; 2]; RATE as usize + 1]);
    doings.drive(0, &AMIGA, true, 0);
    n.mix(&mut doings, |_| Some(0), TICKS, &mut sound);
    assert!(loudest(&sound) == 0 && n.voices.iter().all(Option::is_none));
}
