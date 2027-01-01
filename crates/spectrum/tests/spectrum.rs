//! The whole machine with small programs, made here as bytes or those of programs/: time, waiting, the bus, the border, tapes, snapshots, states. The real ROM isn't needed.

// A sum has the clocks waited in front and those of the access behind: a 0 says that nobody waited.
#![allow(clippy::identity_op)]

use flyback_spectrum::keys::{ENTER, Matrix};
use flyback_spectrum::tape::{self, Tape};
use flyback_spectrum::{HEIGHT, Hold, Model, Spectrum, WIDTH, made, snapshot, stick};

/// Switched on with this program somewhere, which is about to run at this clock of a picture.
fn with(model: Model, at: u16, program: &[u8], now: i32) -> Spectrum {
    let data = made::z80(model, &[0]);
    let mut s = snapshot::open(&data, false).expect("a snapshot");
    (s.now, s.cpu.pc, s.cpu.sp) = (now, at, 0xBFF0);
    let mut m = Spectrum::of(&s, made::rom(model).into());
    program.iter().zip(at..).for_each(|(b, at)| m.board.poke(at, *b));
    m
}

/// Clocks of so many instructions.
fn clocks(m: &mut Spectrum, n: usize) -> Vec<i32> {
    (0..n).map(|_| {
        let before = m.board.now();
        m.cpu.step(&mut m.board);
        m.board.now() - before
    }).collect()
}

fn run(m: &mut Spectrum, pictures: usize) -> Vec<[i16; 2]> {
    let mut sound = Vec::new();
    (0..pictures).for_each(|_| m.run_picture(&mut sound));
    sound
}

/// The first byte of the picture is fetched at this clock, and from one before on whoever wants the memory waits.
fn first(model: Model) -> i32 {
    model.timing().first
}

#[test]
fn who_wants_the_picture_s_memory_waits() {
    for model in [Model::K48, Model::K128] {
        let at = first(model);
        // NOPs: the first one waits for 6 clocks, and is done in step with the chip then.
        assert_eq!(clocks(&mut with(model, 0x6000, &[0; 8], at), 4), [10, 8, 8, 8], "{model:?}");
        assert_eq!(clocks(&mut with(model, 0x6000, &[0; 8], at - 4), 2), [4, 10]);
        assert_eq!(clocks(&mut with(model, 0x6000, &[0; 8], at + 6), 2), [4, 8 + 2 - 2]);
        // Elsewhere nobody waits, and not beside the picture.
        assert_eq!(clocks(&mut with(model, 0x9000, &[0; 8], at), 2), [4, 4]);
        assert_eq!(clocks(&mut with(model, 0x6000, &[0; 8], at + 128), 2), [4, 4]);
        // INC (HL) with HL = 4000: the instruction, then the byte, a clock more, and back.
        let mut m = with(model, 0x9000, &[0x34], at - 4);
        m.cpu.set_pair(4, 0x4000);
        assert_eq!(clocks(&mut m, 1), [4 + (6 + 3) + (5 + 1) + (0 + 3)]);
    }
    // The bank at C000 waits on a 128K if its number is odd; on a 48K there is none.
    for (paging, waits) in [(0x10, false), (0x11, true), (0x12, false), (0x13, true), (0x14, false), (0x15, true), (0x16, false), (0x17, true)] {
        let mut s = snapshot::open(&made::z80(Model::K128, &[0]), false).expect("a snapshot");
        (s.now, s.cpu.pc, s.paging) = (first(Model::K128), 0xC000, paging);
        assert_eq!(clocks(&mut Spectrum::of(&s, made::rom(Model::K128).into()), 1), [if waits { 10 } else { 4 }], "{paging}");
    }
}

#[test]
fn ports_wait_as_the_table_has_it() {
    // IN A,(C) is 4 + 4 and the port. By the address and whether it is the ULA's: N:4, N:1 C:3, C:1 C:3, and C:1 four times.
    for model in [Model::K48, Model::K128] {
        let port = |port: u16, now: i32| {
            let mut m = with(model, 0x9000, &[0xED, 0x78], now - 8);
            m.cpu.set_pair(0, port);
            clocks(&mut m, 1)[0] - 8
        };
        let at = first(model);
        assert_eq!([port(0x80FF, at), port(0x80FE, at), port(0x40FE, at), port(0x40FF, at)], [4, 1 + (5 + 3), (6 + 1) + (0 + 3), (6 + 1) + (0 + 1) + (6 + 1) + (0 + 1)], "{model:?}");
    }
}

#[test]
fn a_picture_is_as_long_as_it_was() {
    for (model, all) in [(Model::K48, 69_888), (Model::K128, 70_908)] {
        assert_eq!(model.timing().picture(), all);
        // HALT and interrupts: one in each picture.
        let mut m = with(model, 0x9000, &[0xFB, 0x76, 0x18, 0xFD], 0);
        m.cpu.mode = 1;
        run(&mut m, 50);
        assert_eq!(u16::from_le_bytes([m.board.peek(0x5C00), m.board.peek(0x5C01)]), 50, "{model:?}");
    }
}

#[test]
fn an_interrupt_has_an_end() {
    // Whoever allows them too late has missed it. EI counts from the instruction behind it on.
    for (model, asks) in [(Model::K48, 32), (Model::K128, 36)] {
        for (now, comes) in [(asks - 9, true), (asks - 8, false)] {
            let mut m = with(model, 0x9000, &[0xFB, 0x00, 0x18, 0xFE], now);
            m.cpu.mode = 1;
            run(&mut m, 1);
            assert_eq!(m.board.peek(0x5C00) == 1, comes, "{model:?} {now}");
        }
    }
}

#[test]
fn nobody_on_the_bus_is_the_picture() {
    // IN A,(FF): the port is read in the last clock, 11 after the beginning. What lies there is the picture's byte, its colours, the next ones, and nothing.
    for model in [Model::K48, Model::K128] {
        let seen: Vec<u8> = (0..8).map(|i| {
            let mut m = with(model, 0x9000, &[0xDB, 0xFF], first(model) + 1 - 10 + i);
            [(0x4000, 0x11), (0x5800, 0x22), (0x4001, 0x33), (0x5801, 0x44)].iter().for_each(|(at, b)| m.board.poke(*at, *b));
            m.cpu.a = 0xFF;
            clocks(&mut m, 1);
            m.cpu.a
        }).collect();
        let begin = seen.iter().position(|b| *b == 0x11).expect("the first byte");
        // In clock 14338 of a 48K and 14364 of a 128K, as the tables have it.
        assert_eq!(first(model) + 1 - 10 + begin as i32 + 10, if model == Model::K48 { 14_338 } else { 14_364 });
        let all: Vec<u8> = (0..8).map(|i| seen[(begin + i) % 8]).collect();
        assert_eq!(all[..4], [0x11, 0x22, 0x33, 0x44], "{model:?} {seen:x?}");
        assert!(seen.iter().filter(|b| **b == 0xFF).count() >= 3, "{seen:x?}");
    }
}

/// How a picture looks as rows of letters would be too much: the colours of a line that change, with the place.
fn changes(m: &Spectrum, y: usize) -> Vec<(usize, u8)> {
    let line = &m.board.screen.dots[y * WIDTH..][..WIDTH];
    (0..WIDTH).filter(|x| *x == 0 || line[*x] != line[*x - 1]).map(|x| (x, line[x])).collect()
}

#[test]
fn the_border_changes_in_steps_of_eight_dots() {
    // OUT (FE),A with colours 2 and 5 in turn, all through the picture: 11 + 4 + 4 + 12 clocks or so.
    let mut m = with(Model::K48, 0x9000, &[0x3E, 2, 0xD3, 0xFE, 0x3E, 5, 0xD3, 0xFE, 0x18, 0xF6], 0);
    run(&mut m, 1);
    for y in [0, 10, HEIGHT - 1] {
        let all = changes(&m, y);
        assert!(all.len() >= 7 && all.iter().all(|(x, c)| x % 8 == 0 && matches!(c, 2 | 5)), "{all:?}");
    }
}

/// Loads a tape with the ROM of our own, Enter held for a moment. How many pictures it took until the program runs.
fn load(model: Model, tape: &[u8], quick: bool) -> (Spectrum, usize) {
    let mut m = Spectrum::new(model, made::rom(model).into(), false);
    (m.board.tape, m.quick) = (Some(Tape::new(tape).expect("a tape")), quick);
    m.set_sound_rate(48_000);
    run(&mut m, 20);
    let mut enter = Hold::default();
    enter.keys.press_all(&[ENTER]);
    m.hold(enter);
    run(&mut m, 2);
    m.hold(Hold::default());
    for i in 0..3000 {
        if m.cpu.pc >= 0x8000 {
            return (m, i);
        }
        run(&mut m, 1);
    }
    panic!("it never runs: pc {:x}, tape {}", m.cpu.pc, m.board.tape.as_ref().unwrap().told());
}

#[test]
fn tapes_load_as_they_did_and_at_once() {
    for model in [Model::K48, Model::K128] {
        let tap = made::tap(made::PROBE);
        // Both heads, 8063 and 3223 times 2168 clocks, a second between them, and 247 bytes: some 9 seconds.
        let (_, real) = load(model, &tap, false);
        assert!((440..500).contains(&real), "{real}");
        let (_, quick) = load(model, &tap, true);
        assert!(quick <= 2, "{quick}");
        // One with a loader of its own takes its time, and is found by how it listens.
        let (_, own) = load(model, &made::fast_tape(made::PROBE), true);
        assert!((50..200).contains(&own), "{own}");
    }
}

#[test]
fn a_damaged_block_is_no_good_one() {
    for quick in [false, true] {
        let mut tape = made::tap(made::PROBE);
        *tape.last_mut().unwrap() ^= 1;
        let mut m = Spectrum::new(Model::K48, made::rom(Model::K48).into(), false);
        (m.board.tape, m.quick) = (Some(Tape::new(&tape).unwrap()), quick);
        let mut enter = Hold::default();
        enter.keys.press_all(&[ENTER]);
        run(&mut m, 20);
        m.hold(enter);
        run(&mut m, 2);
        m.hold(Hold::default());
        run(&mut m, 900);
        // Our ROM makes the border red then.
        assert_eq!((m.board.screen.border, m.cpu.pc < 0x4000), (2, true), "{quick}");
    }
}

/// What the real ROM leaves behind, as Mark Woodmass' tape test shows it: A and flags, how far it got, how much is left.
#[test]
fn the_quick_way_ends_like_the_slow_one() {
    let data: Vec<u8> = (0..0x40).collect();
    let sum = (0..=0x20).fold(0xFF, |all, b| all ^ b);
    for (flag, size, wants, ends) in [
        (0xFF, 0x40, 0x40, (0x0093, 0x40, 0)),
        // The next byte isn't the sum.
        (0xFF, 0x40, 0x20, ((sum as u16) << 8 | 0x82, 0x20, 0)),
        (0xFE, 0x20, 0x20, (0x0100, 0, 0x20)),
        // Nothing is wanted: the first byte is the sum.
        (0xFF, 0x20, 0, (0xFF82, 0, 0)),
        // Too short: the last byte is the sum, and none comes after it.
        (0xFF, 0x1E, 0x20, (0x0050, 0x1F, 1)),
    ] {
        let mut m = with(Model::K48, 0x0556, &[], 0);
        let block = made::block(flag, &data[..size]);
        m.board.tape = Some(Tape::new(&[&(block.len() as u16).to_le_bytes()[..], &block].concat()).unwrap());
        m.quick = true;
        (m.cpu.a, m.cpu.f, m.cpu.ix, m.cpu.sp) = (0xFF, 1, 0xA000, 0xBFF0);
        m.cpu.set_pair(2, wants);
        // Where it ends nothing happens any more.
        let mut rom = made::rom(Model::K48);
        rom[0x053F] = 0x76;
        let mut seen = Spectrum::new(Model::K48, rom.into(), false);
        (seen.cpu, seen.quick, seen.board.tape) = (m.cpu.clone(), true, m.board.tape.clone());
        run(&mut seen, 1);
        let cpu = &seen.cpu;
        assert_eq!(((cpu.a as u16) << 8 | cpu.f as u16, cpu.ix - 0xA000, cpu.pair(2)), ends, "{flag:x} {size:x} {wants:x}");
    }
}

#[test]
fn whoever_reads_the_port_of_the_banks_writes_it() {
    // IN A,(C) with BC = 7FFD, outside of the picture: FF is on the bus, which also locks it.
    let mut m = with(Model::K128, 0x9000, &[0xED, 0x78], 0);
    m.cpu.set_pair(0, 0x7FFD);
    clocks(&mut m, 1);
    assert_eq!((m.cpu.a, m.board.paging()), (0xFF, 0xFF));
    let mut m = with(Model::K48, 0x9000, &[0xED, 0x78], 0);
    m.cpu.set_pair(0, 0x7FFD);
    clocks(&mut m, 1);
    assert_eq!(m.board.paging(), 0);
}

#[test]
fn keys_and_joysticks_arrive() {
    let s = snapshot::open(&made::z80(Model::K128, made::PROBE), false).unwrap();
    let mut m = Spectrum::of(&s, made::rom(Model::K128).into());
    m.set_sound_rate(48_000);
    run(&mut m, 5);
    let mut keys = Matrix::default();
    keys.press_all(&['a', 'p', ' ']);
    m.hold(Hold { keys, kempston: Some(stick::FIRE | stick::LEFT) });
    let sound = run(&mut m, 10);
    let rows: Vec<u8> = (0x9000..0x9009).map(|at| m.board.peek(at)).collect();
    assert_eq!(rows, [0x1F, 0x1E, 0x1F, 0x1F, 0x1F, 0x1E, 0x1F, 0x1E, 0x12]);
    assert_eq!((m.board.screen.border, m.board.stick_asked, m.board.keys_asked), (2, 1, 1));
    let mut waits = Spectrum::new(Model::K48, made::rom(Model::K48).into(), false);
    run(&mut waits, 50);
    assert_eq!(waits.board.keys_asked, u8::MAX);
    // 440 Hz, both ways through the middle.
    let late = &sound[sound.len() / 2..];
    let turns = late.windows(2).filter(|w| (w[0][0] < 0) != (w[1][0] < 0)).count();
    assert!((60..400).contains(&turns), "{turns}");
}

#[test]
fn snapshots_of_all_kinds_run() {
    for (data, is_sna, model) in [(made::z80(Model::K48, made::PROBE), false, Model::K48), (made::z80(Model::K128, made::PROBE), false, Model::K128), (made::sna(made::PROBE), true, Model::K48)] {
        let s = snapshot::open(&data, is_sna).unwrap();
        assert_eq!(s.model, model);
        let mut m = Spectrum::of(&s, made::rom(model).into());
        run(&mut m, 20);
        assert!((14..=20).contains(&m.board.peek(0x9009)), "{}", m.board.peek(0x9009));
        // None of them is believed if something is missing.
        for cut in [0, 10, 29, 31, 60, 90, data.len() / 2, data.len() - 1] {
            assert!(snapshot::open(&data[..cut], is_sna).is_err(), "{cut}");
        }
    }
}

#[test]
fn a_state_goes_on_as_if_nothing_had_been() {
    let tape = made::tap(made::PROBE);
    for (model, quick) in [(Model::K48, false), (Model::K128, false), (Model::K128, true)] {
        let mut m = Spectrum::new(model, made::rom(model).into(), false);
        (m.board.tape, m.quick) = (Some(Tape::new(&tape).unwrap()), quick);
        m.set_sound_rate(48_000);
        let mut enter = Hold::default();
        enter.keys.press_all(&[ENTER]);
        m.hold(enter);
        // In the middle of a block, with the tape running.
        run(&mut m, 120);
        let (mut state, mut other) = (Vec::new(), Spectrum::new(model, made::rom(model).into(), false));
        m.save(&mut state, true);
        other.board.tape = Some(Tape::new(&tape).unwrap());
        other.quick = quick;
        assert!(other.restore(&state, true) && other.board.screen.dots == m.board.screen.dots);
        [&mut m, &mut other].iter_mut().for_each(|m| m.hold(Hold::default()));
        assert!(run(&mut m, 700) == run(&mut other, 700) && m.board.screen.dots == other.board.screen.dots && m.cpu.pc == other.cpu.pc, "{model:?}");
        // Damaged ones are refused, or are a machine that runs.
        for i in (0..state.len().min(600)).chain((600..state.len()).step_by(4999)) {
            let mut bad = state.clone();
            bad[i] ^= 0xFF;
            let mut other = m.clone();
            if other.restore(&bad, true) {
                run(&mut other, 2);
            }
            assert!(!m.clone().restore(&state[..i], true));
        }
    }
}

#[test]
fn any_file_is_a_tape_or_none() {
    let all = [made::fast_tape(made::PROBE), made::tap(made::PROBE), made::tzx(&[
        vec![0x24, 3, 0], vec![0x12, 100, 0, 10, 0], vec![0x25], vec![0x13, 2, 50, 0, 60, 0], vec![0x23, 1, 0], vec![0x26, 2, 0, 1, 0, 2, 0], vec![0x12, 10, 0, 1, 0], vec![0x27], vec![0x2B, 1, 0, 0, 0, 1],
        vec![0x19, 27, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 1, 8, 0, 0, 0, 1, 2, 0, 9, 0, 2, 0, 0, 5, 0, 0, 6, 0, 0xA5], vec![0x15, 79, 0, 0, 0, 8, 2, 0, 0, 0xF0, 0x55], vec![0x20, 0, 0],
    ])];
    let mut seed = 1u32;
    for data in &all {
        assert!(Tape::new(data).is_ok());
        for i in 0..4000 {
            let mut bad = data.clone();
            for _ in 0..1 + i % 4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (seed >> 8) as usize % bad.len();
                bad[at] = if seed & 0x80 != 0 { seed as u8 } else { bad[at] ^ 1 << (seed & 7) };
            }
            let Ok(mut tape) = Tape::new(&bad) else { continue };
            for _ in 0..500 {
                if tape.wave(Model::K48).is_none() && tape.is_over() {
                    break;
                }
            }
            while tape.whole_block(Model::K128).is_some() {}
        }
    }
    assert!(tape::is_one(&made::tap(made::PROBE)) && tape::is_one(&all[0]) && !tape::is_one(&made::z80(Model::K48, &[0])) && !tape::is_one(&made::sna(&[0])));
    assert!(Tape::new(b"nothing").is_err() && Tape::new(&made::tap(made::PROBE)[..60]).is_ok());
    assert!(Tape::new(&[]).is_err() && Tape::new(b"ZXTape!\x1a\x01\x14").is_err());
}

#[test]
fn blocks_of_a_tzx_as_described() {
    let waves = |blocks: &[Vec<u8>]| {
        let mut tape = Tape::new(&made::tzx(blocks)).unwrap();
        core::iter::from_fn(|| tape.wave(Model::K48)).map(|w| (w.level as u32, w.clocks)).collect::<Vec<_>>()
    };
    let (tone, pulses) = (vec![0x12, 100, 0, 2, 0], vec![0x13, 2, 50, 0, 60, 0]);
    assert_eq!(waves(&[tone.clone(), pulses.clone()]), [(0, 100), (1, 100), (0, 50), (1, 60)]);
    // Twice, then a level and a jump over one.
    assert_eq!(waves(&[vec![0x24, 2, 0], pulses.clone(), vec![0x25], vec![0x2B, 1, 0, 0, 0, 1], vec![0x23, 2, 0], tone.clone(), pulses.clone()]), [(0, 50), (1, 60), (0, 50), (1, 60), (1, 50), (0, 60)]);
    // A call goes back behind itself.
    assert_eq!(waves(&[vec![0x26, 1, 0, 3, 0], tone.clone(), vec![0x23, 3, 0], pulses.clone(), vec![0x27]]).len(), 4);
    // Three bits of 0xA0 with 10 and 20 clocks, and a pause of 2 ms: an edge first.
    assert_eq!(waves(&[vec![0x14, 10, 0, 20, 0, 3, 2, 0, 1, 0, 0, 0xA0]]), [(0, 20), (1, 20), (0, 10), (1, 10), (0, 20), (1, 20), (0, 3500), (0, 3500)]);
    // Samples: 1100 and 01 of 79 clocks.
    assert_eq!(waves(&[vec![0x15, 79, 0, 0, 0, 6, 1, 0, 0, 0xC4]]), [(1, 158), (0, 237), (1, 79)]);
    // Two kinds of waves for bits, both with an edge first: 1, 0, 1.
    let data = vec![2, 0, 0, 0, 0, 0, 3, 0, 0, 0, 2, 2];
    assert!(waves(&[[&[0x19][..], &[25, 0, 0, 0, 0, 0], &data[2..6], &[0, 0], &[3, 0, 0, 0], &[2, 2], &[0, 5, 0, 5, 0], &[0, 9, 0, 9, 0], &[0xA0]].concat()]) == [(0, 9), (1, 9), (0, 5), (1, 5), (0, 9), (1, 9)]);
}
