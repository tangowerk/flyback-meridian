//! The whole machine with programs of our own.

mod programs;

use luneo_beam_vectrex::beam::Stroke;
use luneo_beam_vectrex::view::{ROWS, Tones, Turn, View};
use luneo_beam_vectrex::{Hold, Vectrex};

const VIEW: View = View { width: 720, height: 576, aspect: 0.9375, turn: Turn::Upright, lines: 548.0, beam: 2.2, glow: 0.02, after: (0.18, 30_000.0) };

fn started(cart: &[u8]) -> Vectrex {
    let mut m = Vectrex::new(&programs::rom(), cart).unwrap();
    m.set_sound_rate(48_000);
    m
}

fn run(m: &mut Vectrex, pictures: usize, hold: Hold) -> Vec<[i16; 2]> {
    let mut sound = Vec::new();
    m.hold(hold);
    (0..pictures).for_each(|_| m.run(30_000, &mut sound));
    sound
}

/// The strokes since the game's last beginning but one, to its last.
fn picture(m: &Vectrex) -> Vec<Stroke> {
    let (now, begins) = (m.board.now(), m.board.begins());
    let age = |at: u32| now.wrapping_sub(at);
    m.trail().iter().filter(|s| age(s.at) >= age(begins[0]) && age(s.at) < age(begins[1])).copied().collect()
}

fn draw(m: &Vectrex, view: &View) -> Vec<u32> {
    let mut out = vec![1; view.width * view.height];
    let tones = Tones::new([1.0; 3]);
    let plan = view.plan(m, &tones);
    let mut light = Vec::new();
    out.chunks_mut(view.width * ROWS).enumerate().for_each(|(i, rows)| plan.draw(i * ROWS, rows, &mut light));
    out
}

fn lit(picture: &[u32]) -> usize {
    picture.iter().filter(|p| **p & 0xFF > 0x60).count()
}

/// Its four lines are as long as the program says, and end where they began, but for what the integrators drift.
#[test]
fn a_square_is_one() {
    let mut m = started(&programs::probe());
    run(&mut m, 20, Hold::default());
    let long: Vec<Stroke> = picture(&m).into_iter().filter(|s| s.cycles > 60).collect();
    assert!(long.len() >= 5, "{long:?}");
    let length = |s: &Stroke| [0, 1].map(|i| (s.to[i] - s.from[i]) as f32);
    // 40 steps for 129 cycles, less what is drawn slowly at both ends.
    for (s, wanted) in long.iter().zip([[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]]) {
        let l = length(s);
        for i in 0..2 {
            assert!((l[i] - wanted[i] * 40.0 * s.cycles as f32).abs() < 200.0, "{s:?} is not {wanted:?}");
        }
    }
    let gap = [0, 1].map(|i| (long[3].to[i] as f32 - long[0].from[i] as f32).abs());
    assert!(gap.iter().all(|g| *g < 900.0), "{gap:?}");
}

#[test]
fn stick_and_buttons_arrive() {
    let mut m = started(&programs::probe());
    run(&mut m, 20, Hold::default());
    assert_eq!(m.board.ram()[0x81..0x84], [0xFF, 0, 0]);
    for (sticks, seen) in [([127, 0], [1, 0]), ([-127, 0], [0xFF, 0]), ([0, 127], [0, 1]), ([0, -127], [0, 0xFF]), ([80, -80], [1, 0xFF]), ([20, -20], [0, 0])] {
        run(&mut m, 3, Hold { sticks: [sticks, [0; 2]], ..Hold::default() });
        assert_eq!(m.board.ram()[0x82..0x84], seen, "{sticks:?}");
    }
    for bit in 0..8 {
        run(&mut m, 3, Hold { buttons: 1 << bit, ..Hold::default() });
        assert_eq!(m.board.ram()[0x81], !(1 << bit));
    }
}

/// With nothing in the slot its own program runs.
#[test]
fn alone() {
    let mut m = started(&[]);
    run(&mut m, 30, Hold::default());
    assert!(lit(&draw(&m, &VIEW)) > 300);
}

/// What stands still is as bright in every picture, whichever part of the game's picture falls into it.
#[test]
fn nothing_blinks() {
    for after in [(0.0, 30_000.0), (0.18, 30_000.0), (0.5, 60_000.0)] {
        let mut m = started(&programs::probe());
        run(&mut m, 30, Hold::default());
        let view = View { after, glow: 0.0, ..VIEW };
        // The square: around the middle. Pictures of 60 a second show it at any place of the game's.
        let mut sums = Vec::new();
        for _ in 0..40 {
            m.run(25_000, &mut Vec::new());
            let out = draw(&m, &view);
            sums.push((250..300).flat_map(|y| (300..480).map(move |x| (x, y))).map(|(x, y)| (out[y * 720 + x] & 0xFF) as u64).sum::<u64>());
        }
        let (least, most) = (*sums.iter().min().unwrap(), *sums.iter().max().unwrap());
        assert!(least > 10_000 && most - least < most / 20, "{after:?}: {least} to {most}");
    }
}

/// As much light in all modes, and turned.
#[test]
fn views() {
    let mut m = started(&programs::probe());
    run(&mut m, 30, Hold { buttons: 0x55, ..Hold::default() });
    let upright = draw(&m, &VIEW);
    for turn in [Turn::Left, Turn::Right] {
        let turned = draw(&m, &View { turn, aspect: 1.0, ..VIEW });
        let straight = draw(&m, &View { aspect: 1.0, ..VIEW });
        assert!(lit(&turned).abs_diff(lit(&straight)) < lit(&straight) / 20);
        // The middle of the picture is that of the glass.
        let (x, y) = straight.iter().enumerate().filter(|(_, p)| **p & 0xFF > 0xA0).map(|(i, _)| (i % 720, i / 720)).next().unwrap();
        let (tx, ty) = if turn == Turn::Left { (y as i32 - 288 + 360, 288 - (x as i32 - 360)) } else { (360 - (y as i32 - 288), x as i32 - 360 + 288) };
        let near = (-2..=2).flat_map(|a| (-2..=2).map(move |b| (tx + a, ty + b))).any(|(x, y)| turned[(y * 720 + x) as usize] & 0xFF > 0x60);
        assert!(near, "{turn:?}: {x} {y} is not at {tx} {ty}");
    }
    let half = draw(&m, &View { height: 288, lines: 274.0, aspect: 1.875, beam: 1.25, ..VIEW });
    let (a, b) = (lit(&upright), 2 * lit(&half));
    assert!(a.abs_diff(b) < a / 3, "{a} {b}");
}

/// A cartridge of 64 KB: the wave is only in its upper half, and heard through the converter.
#[test]
fn two_halves_and_a_voice() {
    let mut m = started(&programs::banked());
    let sound = run(&mut m, 40, Hold::default());
    let loud = |s: &[[i16; 2]]| s.iter().map(|s| s[0].unsigned_abs() as u32).max().unwrap();
    assert!(loud(&sound[20_000..]) > 5_000, "{}", loud(&sound[20_000..]));
    let mut same = programs::banked();
    let lower = same[..0x8000].to_vec();
    same[0x8000..].copy_from_slice(&lower);
    let mut m = started(&same);
    // Without the wave there is the tone of the ROM and what the switching makes.
    let quiet = run(&mut m, 40, Hold::default());
    assert!(loud(&quiet[20_000..]) < loud(&sound[20_000..]));
    assert!(!picture(&m).is_empty());
}

#[test]
fn states_go_on_the_same() {
    for cart in [programs::probe(), programs::heavy(), programs::banked(), Vec::new()] {
        let mut m = started(&cart);
        run(&mut m, 25, Hold { buttons: 3, ..Hold::default() });
        let (state, mark) = (m.save(), m.mark());
        let mut others = [m.restored(&state, false).unwrap(), m.restored(&mark, true).unwrap(), started(&cart).restored(&state, false).unwrap()];
        let hold = Hold { sticks: [[90, -90], [0; 2]], ..Hold::default() };
        let sound = run(&mut m, 7, hold);
        for other in &mut others {
            assert_eq!(run(other, 7, hold), sound);
            assert_eq!(other.save(), m.save());
            assert_eq!(draw(other, &VIEW), draw(&m, &VIEW));
        }
        // Cut off or longer, it is none.
        assert!(m.restored(&state[..state.len() - 1], false).is_none());
        assert!(m.restored(&[&state[..], &[0]].concat(), false).is_none());
    }
}

/// Damaged states are refused or run on somehow.
#[test]
fn damaged_states() {
    let mut m = started(&programs::probe());
    run(&mut m, 25, Hold::default());
    let state = m.save();
    let mut seed = 1u32;
    let mut runs = 0;
    for _ in 0..600 {
        let mut bad = state.clone();
        for _ in 0..1 + seed % 5 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            // Mostly at the beginning, where all but the strokes is.
            let at = (seed >> 8) as usize % if seed & 1 == 0 { 0x700 } else { bad.len() };
            bad[at] = (seed >> 3) as u8;
        }
        if let Some(mut other) = m.restored(&bad, false) {
            run(&mut other, 2, Hold::default());
            draw(&other, &VIEW);
            runs += 1;
        }
    }
    assert!(runs > 100, "{runs}");
}

#[test]
fn what_is_no_cartridge() {
    assert!(Vectrex::new(&[0; 0x1000], &[]).is_err());
    assert!(Vectrex::new(&programs::rom(), &[0; 0x1_0001]).is_err());
    // Odd sizes and chance: it runs on somehow.
    let mut seed = 7u32;
    for size in [1, 3, 100, 0x1234, 0x8000, 0x8001, 0xC000, 0x1_0000] {
        let mut cart: Vec<u8> = (0..size).map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as u8
        }).collect();
        cart[0] = b'g';
        let mut m = started(&cart);
        run(&mut m, 30, Hold { buttons: 0xFF, sticks: [[-128; 2]; 2], pen: Some([0.0; 2]) });
        draw(&m, &VIEW);
    }
}
