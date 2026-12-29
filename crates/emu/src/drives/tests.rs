use super::kinds::{AMIGA, C1541};
use super::*;
use alloc::vec;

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
        let mut doings = Doings::default();
        assert!(n.voices[0].as_ref().unwrap().is_quiet(doings.drive(0, kind, false, 8), Some(0)));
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
            // The strike of an Amiga's step comes when the head is there, not when it starts.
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
    let doing = doings.drive(0, &AMIGA, false, 0);
    n.voices[0].as_mut().unwrap().play(doing, Some(0), TICKS, RATE, &mut [0; PICTURE]);
    assert_eq!(doing.hits.len(), 4);
}

#[test]
fn everything_at_once_has_a_limit() {
    for kind in [&AMIGA, &C1541] {
        for (level, most) in [(1, 12_000), (2, 17_000), (3, 23_000)] {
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
            let mean = all.iter().map(|s| s[0] as i64).sum::<i64>() / all.len() as i64;
            // What is bent isn't quite even any more.
            assert!(mean.abs() < most as i64 / 10, "{level}: {mean}");
        }
    }
    // Into sound that is as loud as can be: it doesn't wrap around.
    let mut n = noise(3);
    let mut sound = vec![[i16::MAX, i16::MIN]; PICTURE];
    for _ in 0..2 {
        let mut doings = Doings::default();
        doings.drive(0, &C1541, true, 0).bump(0);
        n.mix(&mut doings, |_| None, TICKS, &mut sound);
    }
    assert!(sound.iter().all(|s| s[0] > 9000 && s[1] < -9000));
}

#[test]
fn motor_and_steps_have_no_constant_part() {
    for kind in [&AMIGA, &C1541] {
        let mut n = noise(3);
        for steps in [&[][..], if kind.places == 0 { &[0, 20_000, 40_000, 60_000, 80_000] } else { &[0] }] {
            let all: Sound = (0..500).flat_map(|_| next(&mut n, kind, true, 4, steps, &[])).collect();
            let mean = all.iter().map(|s| s[0] as i64).sum::<i64>() as f64 / all.len() as f64;
            assert!(mean.abs() < 60.0, "{mean}");
        }
    }
}

#[test]
fn the_same_gives_the_same_at_any_rate() {
    for rate in [48_000, 47_900, 44_100] {
        let play = || {
            let mut n = noise(2);
            n.set_rate(rate);
            (0..40).flat_map(|i| next(&mut n, &C1541, i > 5, i / 3, &[i as u32 * 100][..(i % 3 == 0) as usize], &[])).collect::<Sound>()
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
    assert!(sound == next(&mut other, &AMIGA, true, 3, &[], &[]) && loudest(&sound[..20]) < 250, "{}", loudest(&sound[..20]));
}

#[test]
fn two_drives_are_apart() {
    for (place, louder) in [(0, 1), (1, 0)] {
        let mut n = noise(3);
        let mut sound = vec![[0; 2]; PICTURE];
        for steps in [0, 1] {
            let mut doings = Doings::default();
            for drive in 0..2 {
                let doing = doings.drive(drive, &AMIGA, false, 0);
                (0..steps * (drive == place) as u32).for_each(|_| doing.step(0));
            }
            n.mix(&mut doings, |_| None, TICKS, &mut sound);
        }
        let side = |i: usize| sound.iter().map(|s| (s[i] as i64).pow(2)).sum::<i64>();
        assert!(side(louder) > side(1 - louder) && side(1 - louder) > 0);
    }
}

#[test]
fn a_disk_goes_in_and_out() {
    let mut n = noise(3);
    let mut loud = [None, Some(0), Some(0), None].map(|disk| {
        let (mut doings, mut sound) = (Doings::default(), vec![[0; 2]; PICTURE]);
        doings.drive(0, &AMIGA, false, 0);
        n.mix(&mut doings, |_| disk, TICKS, &mut sound);
        // Until it is over.
        (0..20).for_each(|_| n.mix(&mut { let mut d = Doings::default(); d.drive(0, &AMIGA, false, 0); d }, |_| disk, TICKS, &mut vec![[0; 2]; PICTURE]));
        loudest(&sound)
    }).into_iter();
    let mut next = || loud.next().unwrap();
    let (first, inside, rest, out) = (next(), next(), next(), next());
    assert!(first == 0 && rest == 0 && inside > 500 && out > 500, "{first} {inside} {rest} {out}");
}

/// Whoever steps as fast as the recorded drive did hears the recording, with nothing cut or doubled.
#[test]
fn a_seek_is_the_recorded_one() {
    let seek = &AMIGA.steps[2];
    let mut voice = Voice::new(Doings::default().drive(0, &AMIGA, false, 0), None, 0);
    let mut out = vec![0; seek.clip.len as usize];
    (voice.step.seek, voice.since) = (2, 0);
    // From its first step on, which the next one found is not.
    voice.step.number = 0;
    voice.step.left = Some(1);
    voice.steps.now = Tape::new(seek.clip, 0, 256, 1);
    let mut at = seek.step >> 8;
    voice.steps.now.play(1 << 16, &mut out[..at as usize]);
    for number in 1..seek.steps {
        voice.strike(Hit::Step);
        assert_eq!((voice.step.seek, voice.step.number), (2, number));
        voice.steps.now.level = ((seek.clip.peak as i64 * 256) >> 8) as i32;
        let to = ((number + 1) * seek.step) >> 8;
        voice.steps.play(1 << 16, &mut out[at as usize..to as usize]);
        at = to;
    }
    let mut whole = vec![0; at as usize];
    Tape::new(seek.clip, 0, 256, 1).play(1 << 16, &mut whole);
    let off = whole.iter().zip(&out).map(|(a, b)| (a - b).abs()).max().unwrap();
    assert!(off < 40 && loudest(&[[*whole.iter().max().unwrap() as i16; 2]]) > 3000, "{off}");
}

/// The ring of a motor has no seam: the step from its end to its beginning is one like all others.
#[test]
fn a_motor_goes_round() {
    for kind in [&AMIGA, &C1541] {
        let data: Vec<i32> = RECORDINGS[kind.run.from as usize..][..kind.run.len as usize].iter().map(|b| UNPACKED[*b as usize] as i32).collect();
        let largest = data.windows(2).map(|w| (w[0] - w[1]).abs()).max().unwrap();
        assert!((data[0] - data[data.len() - 1]).abs() <= largest / 2, "{} of {largest}", data[0] - data[data.len() - 1]);
    }
}

#[test]
fn all_pieces_are_there() {
    for kind in [&AMIGA, &C1541] {
        let steps = kind.steps.iter().flat_map(|s| [s.clip, s.end]);
        for clip in steps.chain([kind.bump, kind.up, kind.run, kind.down, kind.inwards, kind.outwards]) {
            assert!((clip.from + clip.len) as usize <= RECORDINGS.len());
        }
        assert!(kind.steps.iter().all(|s| (s.steps * s.step) >> 8 <= s.clip.len));
    }
    assert!(RECORDINGS.len() < 60_000 && UNPACKED[0] == 0 && UNPACKED[0x7F] > 32_000 && UNPACKED[0xFF] == -UNPACKED[0x7F]);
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
