use super::*;
use std::{vec, vec::Vec};

const SIZES: [(usize, usize); 9] = [(720, 480), (720, 576), (1280, 720), (256, 240), (384, 288), (720, 240), (1920, 1080), (100, 60), (1, 1)];

fn time(frame: u32) -> Option<Time> {
    let ms = frame as u64 * 20;
    Some(Time { minutes: (ms / 60_000 % 1440) as u16, ms: (ms % 60_000) as u16 })
}

fn drawn(stage: &mut Stage, size: (usize, usize), moment: &Moment) -> Vec<u32> {
    let mut pixels = vec![u32::MAX; size.0 * size.1];
    stage.begin(size, moment);
    pixels.chunks_mut(size.0).enumerate().for_each(|(y, line)| stage.draw(y, line));
    pixels
}

fn moving() -> impl Iterator<Item = Saver> {
    Saver::MOVE.into_iter()
}

/// Any screen at any time, also after months and with sizes nobody has.
#[test]
fn draws_every_size() {
    for saver in Saver::ALL {
        for (n, size) in SIZES.into_iter().enumerate() {
            let mut stage = Stage::new(saver, n as u32 * 77);
            for frame in [0, 1, 77, 1000, 12_345, 1 << 31, u32::MAX - 1, u32::MAX] {
                let time = time(frame).filter(|_| frame % 2 == 0);
                assert!(drawn(&mut stage, size, &Moment { frame, left: None, time }).iter().all(|p| *p <= 0xFF_FFFF), "{saver:?} {size:?} {frame}");
            }
        }
    }
}

#[test]
fn they_come_from_black_and_go_there() {
    for saver in moving() {
        let mut stage = Stage::new(saver, 5);
        let mut most = |frame, left| drawn(&mut stage, (360, 288), &Moment { frame, left, time: time(frame) }).iter().flat_map(|p| [p >> 16, p >> 8 & 255, p & 255]).max().unwrap();
        assert_eq!((most(0, None), most(9000, Some(0))), (0, 0), "{saver:?}");
        assert!(most(FADE, None) > 100 && most(9000, Some(9999)) > 100, "{saver:?}");
        assert!(most(3, None) < 40, "{saver:?}");
    }
}

/// Each picture is another one: nothing goes only every second time.
#[test]
fn all_pictures_differ() {
    for saver in moving() {
        let mut stage = Stage::new(saver, 8);
        let all: Vec<_> = (200..230).map(|frame| drawn(&mut stage, (720, 576), &Moment { frame, left: None, time: time(frame) })).collect();
        assert!(all.windows(2).all(|w| w[0] != w[1]), "{saver:?}");
    }
}

/// No place stays bright, nor is one much brighter than all others: both would burn in.
#[test]
fn nothing_stays() {
    let size = (90, 72);
    for saver in moving() {
        let mut stage = Stage::new(saver, 3);
        let mut sum = vec![[0u32; 3]; size.0 * size.1];
        // An evening of four hours.
        const PICTURES: u32 = 1200;
        for frame in (0..PICTURES).map(|i| 100 + i * 601) {
            for (sum, p) in sum.iter_mut().zip(drawn(&mut stage, size, &Moment { frame, left: None, time: time(frame) })) {
                (0..3).for_each(|i| sum[i] += p >> (16 - 8 * i) & 255);
            }
        }
        let bright: Vec<u32> = sum.iter().map(|s| s.iter().max().unwrap() / PICTURES).collect();
        let (most, mean) = (*bright.iter().max().unwrap(), bright.iter().sum::<u32>() / bright.len() as u32);
        println!("{saver:?}: {most} at most, {mean} on average");
        assert!(most < 128 && mean < 100, "{saver:?}: {most}, {mean}");
    }
}

#[test]
fn names_and_turns() {
    for (saver, name) in Saver::ALL.into_iter().zip(NAMES) {
        assert_eq!((Saver::from_name(name), saver.name()), (Some(saver), name));
    }
    assert_eq!(Saver::from_name("x"), None);
    let mut last = None;
    let mut seen = Vec::new();
    for seed in 0..300 {
        let next = Saver::any(seed, last, seed % 2 == 0);
        assert!(Some(next) != last && moving().any(|s| s == next) && (next != Saver::Clock || seed % 2 == 0));
        last = Some(next);
        seen.push(next);
    }
    assert!(moving().all(|s| seen.contains(&s)));
}

#[test]
fn sines() {
    for i in -2000..2000 {
        let x = i as f32 / 700.0;
        assert!((wave(x) - (x * std::f32::consts::TAU).sin()).abs() < 0.0015, "{x}");
    }
    assert_eq!((swing(0, 100), swing(50, 100), swing(75, 100)), (0.0, 1.0, 0.5));
}

/// The name does hit a corner now and then.
#[test]
fn there_are_sparks() {
    let mut name = name::Name::default();
    assert!((0..8).any(|seed| (0..20_000).any(|frame| {
        name.begin((720, 576), frame, hash(seed), 1.0);
        name.has_sparks()
    })));
}
