//! The whole machine with programs of our own.

mod programs;

use flyback_vectrex::beam::Stroke;
use flyback_vectrex::cpu::Bus;
use flyback_vectrex::view::{ROWS, Tones, Turn, View};
use flyback_vectrex::{Hold, Vectrex};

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
    m.trail().iter().filter(|s| age(s.at) >= age(begins[0]) && age(s.at) < age(begins[1])).collect()
}

fn saved(m: &mut Vectrex) -> Vec<u8> {
    let mut out = Vec::new();
    m.save(&mut out);
    out
}

fn draw(m: &Vectrex, view: &View) -> Vec<u32> {
    let mut out = vec![1; view.width * view.height];
    let tones = Tones::new([1.0; 3]);
    let plan = view.plan(m, &tones, None);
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

/// Many cycles at once are the same as one after the other: that way it goes with a light pen, here one that is far from everything.
#[test]
fn in_leaps_or_step_by_step() {
    for cart in [programs::probe(), programs::heavy(), programs::banked(), Vec::new()] {
        let (mut leaps, mut steps) = (started(&cart), started(&cart));
        for i in 0..60u32 {
            let hold = Hold { buttons: (i / 3 * 37) as u8, sticks: [[(i * 9 % 250) as u8 as i8, 60], [0, -90]], pen: None };
            let sounds = [run(&mut leaps, 1, hold), run(&mut steps, 1, Hold { pen: Some([1e9; 2]), ..hold })];
            assert!(sounds[0] == sounds[1], "{i}");
            assert_eq!(leaps.board.via.registers(), steps.board.via.registers(), "{i}");
            assert!(leaps.trail().iter().eq(steps.trail().iter()) && leaps.board.ram() == steps.board.ram() && leaps.cpu.pc == steps.cpu.pc, "{i}");
            assert_eq!(leaps.board.beam.place(), steps.board.beam.place(), "{i}");
        }
    }
}

/// The same with interrupts, for which the cycle counts that they are heard in: each writes down where the timer was.
#[test]
fn interrupts_in_leaps() {
    const ROM: &str = "
        org $E000
begin:  lds #$CBEA
        lda #$D0
        tfr $8B
        ldd #$9FFF
        std ddrb
        lda #$40        ; the first timer goes round, and calls
        sta aux
        lda #$C0
        sta $D00E
        lda #$35
        sta t1low
        lda #1
        sta t1high
        ldx #$C900
        stx $C8F0
        andcc #$EF
loop:   mul
        inc count
        leay 1,y
        bra loop
call:   ldb t1low
        ldx $C8F0
        stb ,x+
        cmpx #$C980
        bne back
        ldx #$C900
back:   stx $C8F0
        rti
        org $FFF0
        fdb begin, begin, begin, begin, call, begin, begin, begin
    ";
    let rom = programs::assemble(&format!("{}{ROM}", programs::NAMES), 0xE000, 0x2000, 0xD0);
    let [mut leaps, mut steps] = [None, Some([1e9; 2])].map(|pen| {
        let mut m = Vectrex::new(&rom, &[]).unwrap();
        m.hold(Hold { pen, ..Hold::default() });
        m
    });
    for i in 0..5 {
        [&mut leaps, &mut steps].into_iter().for_each(|m| m.run(30_000, &mut Vec::new()));
        assert!(leaps.board.ram() == steps.board.ram() && leaps.cpu.pc == steps.cpu.pc, "{i}");
    }
    let seen = &leaps.board.ram()[0x100..0x180];
    // It is never answered at the same moment, as an instruction has to end first: the longest one lasts 11 cycles. At best the processor hears it one cycle
    // after the flag, puts everything on the stack for 19 and reads in the 4th of the next instruction: from $135 on the timer has gone 23 further.
    let (least, most) = (*seen.iter().min().unwrap(), *seen.iter().max().unwrap());
    assert!(most == 0x35 - 23 && (9..=11).contains(&(most - least)), "{least} to {most}");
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
    for cart in [programs::probe(), programs::heavy(), programs::banked(), programs::memory(), Vec::new()] {
        let mut m = started(&cart);
        run(&mut m, 25, Hold { buttons: 3, ..Hold::default() });
        let (state, mut mark) = (saved(&mut m), vec![7]);
        m.mark(&mut mark);
        let memory = m.memory().0.to_vec();
        // One that goes on for a while and comes back.
        let mut back = m.clone();
        run(&mut back, 30, Hold::default());
        assert!(back.back_to(&mark[1..]));
        back.memory().0.copy_from_slice(&memory);
        let mut others = [m.restored(&state).unwrap(), back, started(&cart).restored(&state).unwrap()];
        let hold = Hold { sticks: [[90, -90], [0; 2]], ..Hold::default() };
        let sound = run(&mut m, 7, hold);
        for other in &mut others {
            assert_eq!(run(other, 7, hold), sound);
            assert_eq!(saved(other), saved(&mut m));
            assert_eq!(draw(other, &VIEW), draw(&m, &VIEW));
        }
        // Cut off or longer, it is none.
        assert!(m.restored(&state[..state.len() - 1]).is_none());
        assert!(m.restored(&[&state[..], &[0]].concat()).is_none());
    }
}

/// A program that writes behind its ROM has memory there, and keeps what it has in it; a light pen on one of its lines is seen in each picture.
#[test]
fn memory_on_the_cartridge() {
    let on_it = Hold { pen: Some([5_000.0, 2_600.0]), ..Hold::default() };
    let beside = Hold { pen: Some([-5_000.0, 2_600.0]), ..Hold::default() };
    let mut m = started(&programs::memory());
    run(&mut m, 20, beside);
    let count = |m: &Vectrex| [0x2000, 0x27FF].map(|at| m.board.peek(at));
    let [seen, pictures] = count(&m);
    assert!(seen == 0 && (10..=20).contains(&pictures), "{seen} {pictures}");
    assert_eq!([0x2400, 0x2401, 0x2402].map(|at| m.board.peek(at)), [0x14, 0x14, 0]);
    // Where the numbers say, and not in the middle.
    let first = picture(&m).into_iter().find(|s| s.cycles > 60).unwrap();
    assert!(first.from.iter().all(|v| (2_000..3_500).contains(v)), "{first:?}");
    run(&mut m, 30, on_it);
    let [seen, now] = count(&m);
    assert!(seen > 25 && seen.abs_diff(now - pictures) <= 1, "{seen} of {}", now - pictures);
    // It is in the states, and one without it takes it away.
    let state = saved(&mut m);
    let fresh = started(&programs::memory());
    assert_eq!(count(&fresh.restored(&state).unwrap()), [seen, now]);
    let empty = saved(&mut fresh.clone());
    assert!(empty.len() + 0x800 <= state.len());
    assert!(m.restored(&empty).unwrap().board.peek(0x27FF) != now);
}

/// A cartridge that only reads has none, and neither has one whose ROM is there itself: writing does nothing.
#[test]
fn no_memory_where_there_is_rom() {
    let long: Vec<u8> = [programs::probe(), vec![7; 0x2000]].concat();
    for (cart, writes) in [(programs::probe(), false), (long, true), (Vec::new(), true)] {
        let mut m = started(&cart);
        run(&mut m, 20, Hold::default());
        let before = (saved(&mut m).len(), m.board.peek(0x2000));
        if writes {
            m.board.write(0x2000, 0x55);
            m.run(1, &mut Vec::new());
        }
        assert_eq!((saved(&mut m).len(), m.board.peek(0x2000)), before);
    }
}

/// Both things that a state has only for some: a film, and memory.
#[test]
fn a_film_and_memory() {
    let film = programs::film(300);
    let mut m = started(&programs::film_player());
    watch(&mut m, Some(&film), 0, 50);
    let only_film = saved(&mut m);
    m.board.write(0x2000, 0x55);
    m.board.write(0x27FF, 0xAA);
    m.run(1, &mut Vec::new());
    let state = saved(&mut m);
    let see = |m: &Vectrex| [0x2000, 0x27FF, 0x4001].map(|at| m.board.peek(at));
    let other = started(&programs::film_player()).restored(&state).unwrap();
    assert_eq!(see(&other), see(&m));
    assert_eq!(see(&other)[..2], [0x55, 0xAA]);
    let before = m.restored(&only_film).unwrap();
    assert_eq!(see(&before)[2], see(&started(&programs::film_player()).restored(&only_film).unwrap())[2]);
    assert_ne!(see(&before)[1], 0xAA);
}

/// Reads for the machine as a slow card would: an answer comes `late` pictures after the question. What was on the screen after each picture.
fn watch(m: &mut Vectrex, film: Option<&[u8]>, late: usize, pictures: usize) -> Vec<u16> {
    let mut asked = None;
    (0..pictures).map(|_| {
        run(m, 1, Hold::default());
        asked = asked.or_else(|| m.board.film.wants().map(|(from, len)| (late, from, len)));
        match &mut asked {
            Some((0, from, len)) => {
                let some = film.map(|f| &f[f.len().min(*from as usize)..f.len().min(*from as usize + *len)]);
                m.board.film.told(*from, some);
                asked = None;
            }
            Some((left, ..)) => *left -= 1,
            None => {}
        }
        u16::from_le_bytes([m.board.peek(0x4001), m.board.peek(0x4002)])
    }).collect()
}

/// A film of any size comes piece by piece, none twice and none left out, and after the last whole one the first one again, however slow the card is.
#[test]
fn films() {
    // The one byte more is of no piece.
    let film = [programs::film(300), vec![1]].concat();
    for late in [0, 3, 40] {
        let mut m = started(&programs::film_player());
        let mut seen = watch(&mut m, Some(&film), late, 1000);
        assert!(!picture(&m).is_empty() && lit(&draw(&m, &VIEW)) > 100);
        // Until the first one there is the cartridge, over and over.
        seen.retain(|n| *n < 300);
        seen.dedup();
        assert!(seen.len() > 700 && seen.iter().zip((0..300).cycle()).all(|(is, n)| *is == n), "{late}: {} {seen:?}", seen.len());
    }
    // One without a film goes on, and one that never asks is never told.
    let mut m = started(&programs::film_player());
    let before = m.board.now();
    watch(&mut m, None, 2, 20);
    assert!(m.board.now().wrapping_sub(before) > 15 * 30_000 && m.board.film.wants().is_none());
    let mut m = started(&programs::probe());
    run(&mut m, 25, Hold::default());
    assert!(m.board.film.wants().is_none());
}

/// A state has the piece that is seen and the place in the film; what has been read ahead is read again.
#[test]
fn films_have_states() {
    let film = programs::film(300);
    let mut m = started(&programs::film_player());
    watch(&mut m, Some(&film), 0, 150);
    let (state, mut mark, memory) = (saved(&mut m), Vec::new(), m.memory().0.to_vec());
    m.mark(&mut mark);
    let mut back = m.clone();
    watch(&mut back, Some(&film), 0, 200);
    assert!(back.back_to(&mark));
    back.memory().0.copy_from_slice(&memory);
    let others = [m.restored(&state).unwrap(), back, started(&programs::film_player()).restored(&state).unwrap()];
    let wanted = watch(&mut m, Some(&film), 0, 100);
    for (i, mut other) in others.into_iter().enumerate() {
        let mut seen = watch(&mut other, Some(&film), 0, 110);
        // Who has to read again stands still for a picture.
        seen.dedup();
        let mut wanted = wanted.clone();
        wanted.dedup();
        assert_eq!(seen[..90], wanted[..90], "{i}");
    }
    assert!(m.restored(&state[..state.len() - 1]).is_none());
    // Back to where it hadn't begun.
    let fresh = saved(&mut started(&programs::film_player()));
    assert_eq!(watch(&mut m.restored(&fresh).unwrap(), Some(&film), 0, 60).into_iter().find(|n| *n < 300), Some(0));
}

/// Whatever a cartridge does: the machine takes its own state back, and a picture is never much longer than it is to be.
#[test]
fn any_cartridge_has_states() {
    let mut seed = 1u32;
    let mut chance = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed >> 11
    };
    let mut carts = vec![vec![0x10; 0x8000], vec![0x11; 0xC000]];
    carts.extend((0..400).map(|_| {
        // Much of what is rare otherwise: prefixes, and the places of the chips.
        let usual = chance() % 4;
        (0..0x800).map(|_| if chance() % 4 < usual { [0x10, 0x11, 0xD0, 0xB7, 0x97, 0x86][chance() as usize % 6] } else { chance() as u8 }).collect()
    }));
    for (i, mut cart) in carts.into_iter().enumerate() {
        cart[0] = b'g';
        let mut m = started(&cart);
        for _ in 0..8 {
            let before = m.board.now();
            run(&mut m, 1, Hold::default());
            assert!(m.board.now().wrapping_sub(before) < 30_100, "cartridge {i}: {} cycles", m.board.now().wrapping_sub(before));
            let state = saved(&mut m);
            m = m.restored(&state).unwrap_or_else(|| panic!("cartridge {i}: its own state"));
        }
    }
}

/// Damaged states are refused or run on somehow.
#[test]
fn damaged_states() {
    let mut m = started(&programs::probe());
    run(&mut m, 25, Hold::default());
    let state = saved(&mut m);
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
        if let Some(mut other) = m.restored(&bad) {
            run(&mut other, 2, Hold::default());
            draw(&other, &VIEW);
            runs += 1;
        }
    }
    assert!(runs > 100, "{runs}");
}

/// The programs as files, for the tests of all systems (crates/emu-check). `WRITE=1` makes them anew.
#[test]
fn the_files_are_these_programs() {
    for (name, data) in [("rom", programs::rom()), ("probe", programs::probe()), ("heavy", programs::heavy()), ("banked", programs::short_banked()), ("film", programs::film_player()), ("memory", programs::memory())] {
        let path = format!("{}/programs/{name}.bin", env!("CARGO_MANIFEST_DIR"));
        if std::env::var_os("WRITE").is_some() {
            std::fs::write(&path, &data).unwrap();
        }
        assert!(std::fs::read(&path).is_ok_and(|file| file == data), "{name}");
    }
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
