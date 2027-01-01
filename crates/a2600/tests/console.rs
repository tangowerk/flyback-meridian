//! The whole console with small programs, made here as bytes: time, lines of a picture, cartridges, controllers, states.

use flyback_a2600::cart::{Cart, Kind, ways};
use flyback_a2600::palette::{Colours, colours};
use flyback_a2600::{A2600, Config, Hold, Plug, Runs, look_at, stick};

const CONFIG: Config = Config { colours: Colours::Ntsc, lines: 262 };
const PROGRAMS: [(&str, &[u8]); 3] = [("probe", include_bytes!("../programs/probe.bin")), ("paddles", include_bytes!("../programs/paddles.bin")), ("heavy", include_bytes!("../programs/heavy.bin"))];

/// A cartridge of 4 KB with this at its beginning.
fn cartridge(code: &[u8]) -> Vec<u8> {
    let mut rom = code.to_vec();
    rom.resize(0xFFC, 0xEA);
    rom.extend([0x00, 0xF0, 0x00, 0xF0]);
    rom
}

fn console(rom: &[u8]) -> A2600 {
    A2600::new(rom, ways(rom).unwrap()[0], CONFIG)
}

/// One that has run so many instructions.
fn after(code: &[u8], steps: usize) -> A2600 {
    let mut c = console(&cartridge(code));
    (0..steps).for_each(|_| c.cpu.step(&mut c.board));
    c
}

#[test]
fn wsync_waits_for_the_next_line() {
    // STA WSYNC; NOP: wherever it was, the NOP ends two cycles after the line's beginning.
    for waste in 0..40 {
        let code: Vec<u8> = [0x85, 0x02].into_iter().chain(vec![0xEA; waste]).chain([0x85, 0x02, 0xEA]).collect();
        let c = after(&code, waste + 3);
        assert_eq!(c.board.tia.clock, 6, "{waste}");
    }
}

#[test]
fn the_timer_counts() {
    // LDA #n; STA TIMxT; some NOPs; LDA INTIM. The first count comes at once, then one in each interval, and after 0 one in each cycle.
    for (register, every) in [(0x94, 1), (0x95, 8), (0x96, 64)] {
        for start in [0u8, 1, 3, 10] {
            for waste in 0..90usize {
                let mut code = vec![0xA9, start, 0x8D, register, 0x02];
                code.extend(vec![0xEA; waste]);
                code.extend([0xAD, 0x84, 0x02]);
                let c = after(&code, waste + 3);
                // From the write to the read.
                let time = 2 * waste as i32 + 4;
                let counts = 1 + (time - 1).div_euclid(every);
                let through = 1 + start as i32 * every;
                let want = if counts <= start as i32 { start as i32 - counts } else { 255 - (time - through).max(0) } as u8;
                assert_eq!(c.cpu.a, want, "{register:x} {start} after {time}");
            }
        }
    }
}

#[test]
fn a_programs_lines_are_counted_and_stand_still() {
    for ((name, rom), lines) in PROGRAMS.iter().zip([262, 312, 262]) {
        let found = look_at(rom, 60).unwrap();
        assert_eq!((found.lines, found.runs), (lines, Runs::Well), "{name}");
        let mut c = A2600::new(rom, found.way, Config { lines, ..CONFIG });
        c.settle();
        for i in 0..100 {
            c.run_picture(&mut Vec::new());
            assert_eq!(c.board.tv.lines, lines, "{name}: {i}");
        }
        assert_eq!(c.told(), (lines as u32 * 16, lines as u32 * 228), "{name}");
    }
    // Without any sign for a picture there are some all the same, and none is endless.
    let mut c = console(&cartridge(&[0x4C, 0x00, 0xF0]));
    c.run_picture(&mut Vec::new());
    assert!(c.board.tv.lines > 300);
    assert_eq!(look_at(&cartridge(&[0x4C, 0x00, 0xF0]), 20).unwrap().runs, Runs::Lost);
    assert_eq!(look_at(&cartridge(&[0x02]), 20).unwrap().runs, Runs::Jammed);
}

#[test]
fn two_samples_for_each_line() {
    let mut c = console(PROGRAMS[0].1);
    c.settle();
    for _ in 0..20 {
        let mut sound = Vec::new();
        c.run_picture(&mut sound);
        assert!(sound.len().abs_diff(524) <= 1, "{}", sound.len());
    }
}

/// Each 4 KB, or what else a kind has, filled with its number.
fn numbered(size: usize, part: usize) -> Vec<u8> {
    (0..size).map(|i| (i / part) as u8).collect()
}

/// What a cartridge of this kind shows after a touch.
fn cart(rom: &[u8], is: impl Fn(Kind) -> bool) -> Cart {
    let all = ways(rom).unwrap();
    Cart::new(rom, *all.iter().find(|w| is(w.kind())).unwrap_or_else(|| panic!("{all:?}")))
}

fn touch(c: &mut Cart, at: u16) -> u8 {
    let value = c.read(at, 0);
    c.sees(at, value, false);
    value
}

#[test]
fn parts_of_4_kb() {
    for (size, first) in [(0x2000, 0x1FF8), (0x4000, 0x1FF6), (0x8000, 0x1FF4), (0x1_0000, 0x1FE0)] {
        let mut c = cart(&numbered(size, 0x1000), |k| k == Kind::Parts { first });
        for part in (0..(size >> 12) as u16).rev() {
            touch(&mut c, first + part);
            assert_eq!(c.peek(0x1234), part as u8, "{size:x}");
            // A write is a touch, too, and a look from outside is none.
            c.peek(first);
            assert_eq!(c.peek(0x1234), part as u8);
        }
        touch(&mut c, first - 1);
        c.sees(first + 1, 0, true);
        assert_eq!(c.peek(0x1234), 1, "{size:x}");
    }
    // Three parts, and 256 bytes of memory: the first half is to write, the other to read.
    let mut c = cart(&numbered(0x3000, 0x1000), |k| k == Kind::Parts { first: 0x1FF8 });
    c.write(0x1012, 0x77);
    assert_eq!((touch(&mut c, 0x1112), c.peek(0x1200)), (0x77, 2));
    touch(&mut c, 0x1FF9);
    assert_eq!((touch(&mut c, 0x1112), c.peek(0x1200)), (0x77, 1));
}

#[test]
fn a_superchip_is_seen_by_what_is_in_its_place() {
    let mut rom = numbered(0x2000, 0x1000);
    rom.iter_mut().enumerate().for_each(|(i, b)| if i & 0xFFF >= 0x100 { *b ^= i as u8 });
    let mut c = Cart::new(&rom, ways(&rom).unwrap()[0]);
    assert_eq!(c.name(), "f8sc");
    c.write(0x1005, 9);
    assert_eq!(touch(&mut c, 0x1085), 9);
    // To read where it is to be written puts there what is on the lines.
    assert_eq!(c.read(0x1006, 0x5A), 0x5A);
    assert_eq!(c.peek(0x1086), 0x5A);
    rom[3] = 1;
    assert_ne!(Cart::new(&rom, ways(&rom).unwrap()[0]).name(), "f8sc");
}

#[test]
fn windows_of_1_kb() {
    let mut c = cart(&numbered(0x2000, 0x400), |k| k == Kind::E0);
    for window in 0..3u16 {
        for part in 0..8 {
            touch(&mut c, 0x1FE0 + window * 8 + part);
            assert_eq!(c.peek(0x1000 + window * 0x400), part as u8);
        }
    }
    assert_eq!(c.peek(0x1C00), 7);
}

#[test]
fn a_window_and_memory() {
    let mut c = cart(&numbered(0x4000, 0x800), |k| k == Kind::E7);
    for part in 0..7 {
        touch(&mut c, 0x1FE0 + part);
        assert_eq!((c.peek(0x1000), c.peek(0x1A00)), (part as u8, 7));
    }
    touch(&mut c, 0x1FE7);
    c.write(0x1010, 3);
    assert_eq!(touch(&mut c, 0x1410), 3);
    for part in 0..4 {
        touch(&mut c, 0x1FE8 + part);
        c.write(0x1820, 0x40 + part as u8);
    }
    for part in 0..4 {
        touch(&mut c, 0x1FE8 + part);
        assert_eq!(touch(&mut c, 0x1920), 0x40 + part as u8);
    }
    assert_eq!(touch(&mut c, 0x1410), 3, "the other memory is as it was");
}

#[test]
fn parts_by_what_is_written_to_the_console() {
    let mut rom = numbered(0x2000, 0x800);
    rom[0x1F00..0x1F04].copy_from_slice(&[0x85, 0x3F, 0x85, 0x3F]);
    let mut c = cart(&rom, |k| k == Kind::T3f);
    for part in 0..4 {
        c.sees(0x3F, part, true);
        assert_eq!((c.peek(0x1000), c.peek(0x1800)), (part, 3));
    }
    c.sees(0x3F, 1, false);
    assert_eq!(c.peek(0x1000), 3, "to read is nothing");

    let mut rom = numbered(0x8000, 0x800);
    rom[0x7F00..0x7F08].copy_from_slice(&[0xA9, 0x00, 0x85, 0x3E, 0xA9, 0x00, 0x85, 0x3F]);
    let mut c = cart(&rom, |k| k == Kind::T3e);
    for part in 0..32 {
        c.sees(0x3E, part, true);
        c.write(0x1400, part + 1);
    }
    c.sees(0x3F, 5, true);
    assert_eq!(c.peek(0x1000), 5);
    for part in 0..32 {
        c.sees(0x3E, part, true);
        assert_eq!(touch(&mut c, 0x1000), part + 1);
    }
    assert_eq!(c.peek(0x1800), 15);
}

#[test]
fn the_rarer_ones() {
    let mut rom = numbered(0x1_0000, 0x1000);
    (0..16).for_each(|part| rom[part * 0x1000 + 0xF00..][..3].copy_from_slice(&[0x8D, 0xF0, 0xFF]));
    let mut c = cart(&rom, |k| k == Kind::F0);
    for part in 1..20 {
        touch(&mut c, 0x1FF0);
        assert_eq!(c.peek(0x1000), part % 16);
    }

    let mut rom = numbered(0x2000, 0x1000);
    rom[0..6].copy_from_slice(&[0xAD, 0x20, 0x02, 0xAD, 0x40, 0x02]);
    let mut c = cart(&rom, |k| matches!(k, Kind::Ua { .. }));
    for (at, part) in [(0x240, 1), (0x220, 0), (0x240, 1)] {
        c.sees(at, 0, false);
        assert_eq!(c.peek(0x1100), part);
    }

    let mut rom = numbered(0x2000, 0x1000);
    rom[0..12].copy_from_slice(&[0xAD, 0x40, 0x08, 0xAD, 0x00, 0x08, 0xAD, 0x40, 0x08, 0xAD, 0x00, 0x08]);
    let mut c = cart(&rom, |k| k == Kind::Econobank);
    for (at, part) in [(0x840, 1), (0x800, 0)] {
        c.sees(at, 0, false);
        assert_eq!(c.peek(0x1100), part);
    }

    // By the third bit from the top of what follows the address 1FE.
    let mut c = cart(&numbered(0x2000, 0x1000), |k| k == Kind::Fe);
    for (value, part) in [(0xD0, 1), (0xF0, 0), (0xD3, 1)] {
        c.sees(0x1FE, 0, false);
        c.sees(0x1FF, value, false);
        assert_eq!(c.peek(0x1000), part);
    }

    let mut rom = numbered(0x800, 0x800);
    rom[0..3].copy_from_slice(&[0x9D, 0xFF, 0xF3]);
    let mut c = cart(&rom, |k| k == Kind::Cv);
    c.write(0x1400, 0x33);
    assert_eq!(touch(&mut c, 0x1000), 0x33);
}

#[test]
fn what_cannot_be_used_says_so() {
    for (rom, word) in [(vec![], "empty"), (vec![0; 100], "too small"), (vec![0; 600 << 10], "too large"), (vec![0; 8448], "cassette"), (vec![1; 5 << 12], "isn't supported")] {
        assert!(ways(&rom).unwrap_err().contains(word), "{} bytes", rom.len());
    }
    let mut rom = vec![0; 0x8000];
    rom[100..108].copy_from_slice(b"DPC+DPC+");
    assert!(ways(&rom).unwrap_err().contains("DPC+"));
}

/// The kind that runs is found, also where the bytes say nothing: this one goes to its other part by an address that it computes.
#[test]
fn a_trial_says_which_kind_it_is() {
    let heavy = PROGRAMS[2].1;
    assert!(ways(heavy).unwrap().len() > 1);
    let found = look_at(heavy, 60).unwrap();
    assert_eq!(found.way.kind(), Kind::Parts { first: 0x1FF8 });
}

fn with(rom: &[u8], hold: Hold, pictures: usize) -> A2600 {
    let mut c = console(rom);
    c.settle();
    c.hold(hold);
    (0..pictures).for_each(|_| c.run_picture(&mut Vec::new()));
    c
}

#[test]
fn controllers_and_switches() {
    let probe = PROGRAMS[0].1;
    // Its four rows are the joysticks, the switches, the button, and the number of pictures; RAM from 84 on has them.
    let shown = |hold: Hold| {
        let c = with(probe, hold, 3);
        [0x84, 0x85, 0x86].map(|at| c.board.peek(at))
    };
    let usual = Hold::default();
    let [sticks, switches, button] = shown(usual);
    assert_eq!((sticks, switches & 0xCB, button >> 7), (0xFF, 0x0B, 1));
    let of = |plugs| shown(Hold { plugs, ..usual });
    assert_eq!(of([Plug::Joystick(stick::UP), Plug::Joystick(stick::RIGHT)])[0], 0xE7);
    assert_eq!(of([Plug::Joystick(stick::DOWN | stick::LEFT), Plug::Joystick(0)])[0], 0x9F);
    assert_eq!(of([Plug::Joystick(stick::FIRE), Plug::Joystick(0)])[2] >> 7, 0);
    assert_eq!(of([Plug::Paddles([0; 2], 1), Plug::Paddles([0; 2], 2)])[0], 0x7B);
    assert_eq!(shown(Hold { reset: true, ..usual })[1] & 0xCB, 0x0A);
    assert_eq!(shown(Hold { select: true, ..usual })[1] & 0xCB, 0x09);
    assert_eq!(shown(Hold { is_colour: false, ..usual })[1] & 0xCB, 0x03);
    assert_eq!(shown(Hold { hard: [true, false], ..usual })[1] & 0xCB, 0x4B);
    assert_eq!(shown(Hold { hard: [false, true], ..usual })[1] & 0xCB, 0x8B);
}

#[test]
fn a_paddle_takes_longer_the_further_it_is_turned() {
    let lines = [0u8, 64, 128, 192].map(|at| with(PROGRAMS[1].1, Hold { plugs: [Plug::Paddles([at, 255 - at], 0); 2], ..Hold::default() }, 4)).map(|c| [c.board.peek(0x80), c.board.peek(0x81)]);
    assert!(lines.windows(2).all(|w| w[0][0] < w[1][0] && w[0][1] > w[1][1]), "{lines:?}");
}

#[test]
fn a_keypads_keys() {
    // Sends to all pins, and looks at the three lines of each row: LDA #FF; STA SWACNT; LDA #row; STA SWCHA; LDA INPT0; LDX INPT1; LDY INPT4.
    for key in 0..12 {
        for row in 0..4u8 {
            let code = [0xA9, 0xFF, 0x8D, 0x81, 0x02, 0xA9, !(0x10 << row), 0x8D, 0x80, 0x02, 0xA5, 0x08, 0xA6, 0x09, 0xA4, 0x0C];
            let mut c = console(&cartridge(&code));
            c.hold(Hold { plugs: [Plug::Keypad(1 << key), Plug::Joystick(0)], ..Hold::default() });
            (0..7).for_each(|_| c.cpu.step(&mut c.board));
            let is = [c.cpu.a, c.cpu.x, c.cpu.y].map(|v| v & 0x80 == 0);
            assert_eq!(is, [0, 1, 2].map(|column| key == 3 * row as usize + column), "{key} {row}");
        }
    }
}

#[test]
fn states_go_on_and_nonsense_is_refused() {
    for (name, rom) in PROGRAMS {
        let mut c = with(rom, Hold::default(), 30);
        let (mut state, mut mark) = (Vec::new(), Vec::new());
        c.save(&mut state, true);
        c.save(&mut mark, false);
        assert!(mark.len() < 1500, "{}", mark.len());
        let mut other = console(rom).restored(&state, true).unwrap();
        assert_eq!(other.board.tv.shown, c.board.tv.shown, "{name}");
        let mut third = console(rom).restored(&mark, false).unwrap();
        for i in 0..20 {
            let mut sound = [Vec::new(), Vec::new(), Vec::new()];
            c.run_picture(&mut sound[0]);
            other.run_picture(&mut sound[1]);
            third.run_picture(&mut sound[2]);
            assert!(c.board.tv.shown == other.board.tv.shown && c.board.tv.shown == third.board.tv.shown && sound[0] == sound[1] && sound[0] == sound[2], "{name}: picture {i}");
        }
        assert!(other.restored(&state[1..], true).is_none() && other.restored(&state[..state.len() - 1], true).is_none() && other.restored(&[], true).is_none());
        // Whatever else is in it: refused, or it runs and doesn't panic.
        let mut random = 0x1234_5678u32;
        let mut taken = 0;
        for _ in 0..3000 {
            let mut bad = mark.clone();
            for _ in 0..3 {
                random ^= random << 13;
                random ^= random >> 17;
                random ^= random << 5;
                let at = random as usize % bad.len();
                bad[at] = (random >> 24) as u8;
            }
            if let Some(mut c) = other.restored(&bad, false) {
                taken += 1;
                c.run_picture(&mut Vec::new());
                c.told();
            }
        }
        assert!((100..3000).contains(&taken), "{taken}");
    }
}

/// Any bytes as a program: it runs, whatever it does.
#[test]
fn nonsense_runs() {
    let mut random = 0x9E37_79B9u32;
    for size in [0x200, 0x800, 0x1000, 0x2000, 0x3000, 0x4000, 0x8000, 0x1_0000, 0x2000, 0x2800] {
        let rom: Vec<u8> = (0..size)
            .map(|_| {
                random ^= random << 13;
                random ^= random >> 17;
                random ^= random << 5;
                random as u8
            })
            .collect();
        for way in ways(&rom).unwrap() {
            let mut c = A2600::new(&rom, way, CONFIG);
            (0..10).for_each(|_| c.run_picture(&mut Vec::new()));
        }
        look_at(&rom, 20).unwrap();
    }
}

/// 128 colours: sixteen tones of eight steps, each brighter than the one before, and the first one grey.
#[test]
fn colours_get_brighter() {
    let light = |c: u32| ((c >> 16 & 255) * 299 + (c >> 8 & 255) * 587 + (c & 255) * 114) / 1000;
    for of in [Colours::Ntsc, Colours::Pal] {
        let all = colours(of);
        for tone in all.chunks(8) {
            assert!(tone.windows(2).all(|w| light(w[0]) < light(w[1])), "{of:?} {tone:x?}");
        }
        assert!(all[..8].iter().all(|c| c >> 16 == c & 255 && c >> 16 == c >> 8 & 255), "{of:?}");
    }
    // Of SECAM consoles only the brightness counts: there are eight.
    let all = colours(Colours::Secam);
    assert!(all.chunks(8).all(|tone| tone == &all[..8]));
}
