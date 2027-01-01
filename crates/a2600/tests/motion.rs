//! The picture's chip alone, clock by clock, against what people have measured and read from its drawings.

use flyback_a2600::tia::reg::*;
use flyback_a2600::tia::{LINE, Tia};

/// A chip whose registers are written at the ends of cycles, as the processor does it.
struct Chip {
    tia: Tia,
    lines: Vec<[u8; 160]>,
}

impl Chip {
    fn new() -> Self {
        let mut chip = Self { tia: Tia::default(), lines: Vec::new() };
        for (register, value) in [(COLUP0, 2), (COLUP0 + 1, 4), (COLUP0 + 2, 6), (COLUBK, 8), (GRP0, 0x80), (GRP1, 0x80)] {
            chip.at(5, register, value);
        }
        chip
    }

    /// Runs until so many cycles of a line are over, and writes then. In the next line if that is behind already.
    fn at(&mut self, cycle: u32, register: u8, value: u8) {
        self.until(cycle);
        self.tia.write(register, value);
    }

    fn until(&mut self, cycle: u32) {
        loop {
            for _ in 0..3 {
                if self.tia.tick() {
                    self.lines.push(self.tia.dots);
                }
            }
            if self.tia.clock as u32 == cycle * 3 % LINE as u32 {
                return;
            }
        }
    }

    /// The one that is being drawn, to its end.
    fn rest(&mut self) -> [u8; 160] {
        self.until(0);
        *self.lines.last().unwrap()
    }

    /// The next whole line.
    fn line(&mut self) -> [u8; 160] {
        self.until(0);
        self.until(0);
        *self.lines.last().unwrap()
    }
}

fn places(line: &[u8; 160], colour: u8) -> Vec<usize> {
    (0..160).filter(|x| line[*x] == colour).collect()
}

/// How far HMOVE moves, by the cycle in which it is written and the value of the register, 0 to F: to the right, and whether the next line begins with
/// eight black dots. Measured on a console by Brad Mott (Stella mailing list, 1998-04-24). The cycle is the one at whose end it is written.
const MOVES: &str = "
10 0 -1 -2 -2 -2 -2 -2 -2 8 7 6 5 4 3 2 1 *
11 0 -1 -1 -1 -1 -1 -1 -1 8 7 6 5 4 3 2 1 *
12 0 0 0 0 0 0 0 0 8 7 6 5 4 3 2 1 *
13 1 1 1 1 1 1 1 1 8 7 6 5 4 3 2 1 *
14 1 1 1 1 1 1 1 1 8 7 6 5 4 3 2 1 *
15 2 2 2 2 2 2 2 2 8 7 6 5 4 3 2 2 *
16 3 3 3 3 3 3 3 3 8 7 6 5 4 3 3 3 *
17 4 4 4 4 4 4 4 4 8 7 6 5 4 4 4 4 *
18 4 4 4 4 4 4 4 4 8 7 6 5 4 4 4 4 *
19 5 5 5 5 5 5 5 5 8 7 6 5 5 5 5 5 *
20 6 6 6 6 6 6 6 6 8 7 6 6 6 6 6 6 *
21 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
22 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
53 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
54 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
55 0 0 0 0 0 0 0 -1 0 0 0 0 0 0 0 0
56 0 0 0 0 0 0 -1 -2 0 0 0 0 0 0 0 0
57 0 0 0 0 0 -1 -2 -3 0 0 0 0 0 0 0 0
58 0 0 0 0 0 -1 -2 -3 0 0 0 0 0 0 0 0
59 0 0 0 0 -1 -2 -3 -4 0 0 0 0 0 0 0 0
60 0 0 0 -1 -2 -3 -4 -5 0 0 0 0 0 0 0 0
61 0 0 -1 -2 -3 -4 -5 -6 0 0 0 0 0 0 0 0
62 0 0 -1 -2 -3 -4 -5 -6 0 0 0 0 0 0 0 0
63 0 -1 -2 -3 -4 -5 -6 -7 0 0 0 0 0 0 0 0
64 -1 -2 -3 -4 -5 -6 -7 -8 0 0 0 0 0 0 0 0
65 -2 -3 -4 -5 -6 -7 -8 -9 0 0 0 0 0 0 0 -1
66 -2 -3 -4 -5 -6 -7 -8 -9 0 0 0 0 0 0 0 -1
67 -3 -4 -5 -6 -7 -8 -9 -10 0 0 0 0 0 0 -1 -2
68 -4 -5 -6 -7 -8 -9 -10 -11 0 0 0 0 0 -1 -2 -3
69 -5 -6 -7 -8 -9 -10 -11 -12 0 0 0 0 -1 -2 -3 -4
70 -5 -6 -7 -8 -9 -10 -11 -12 0 0 0 0 -1 -2 -3 -4
71 -6 -7 -8 -9 -10 -11 -12 -13 0 0 0 -1 -2 -3 -4 -5
72 -7 -8 -9 -10 -11 -12 -13 -14 0 0 -1 -2 -3 -4 -5 -6
73 -8 -9 -10 -11 -12 -13 -14 -15 0 -1 -2 -3 -4 -5 -6 -7
74 -8 -9 -10 -11 -12 -13 -14 -15 0 -1 -2 -3 -4 -5 -6 -7
75 0 -1 -2 -3 -4 -5 -6 -7 8 7 6 5 4 3 2 1 *
76 0 -1 -2 -3 -4 -5 -6 -7 8 7 6 5 4 3 2 1 *
77 0 -1 -2 -3 -4 -5 -6 -7 8 7 6 5 4 3 2 1 *
78 0 -1 -2 -3 -4 -5 -6 -7 8 7 6 5 4 3 2 1 *
79 0 -1 -2 -3 -4 -5 -6 -7 8 7 6 5 4 3 2 1 *
80 0 -1 -2 -3 -4 -5 -6 -6 8 7 6 5 4 3 2 1 *
81 0 -1 -2 -3 -4 -5 -5 -5 8 7 6 5 4 3 2 1 *
82 0 -1 -2 -3 -4 -5 -5 -5 8 7 6 5 4 3 2 1 *
83 0 -1 -2 -3 -4 -4 -4 -4 8 7 6 5 4 3 2 1 *
84 0 -1 -2 -3 -3 -3 -3 -3 8 7 6 5 4 3 2 1 *
85 0 -1 -2 -2 -2 -2 -2 -2 8 7 6 5 4 3 2 1 *
";

#[test]
fn moves_as_measured() {
    let mut wrong = 0;
    for row in MOVES.lines().filter(|l| !l.is_empty()) {
        let words: Vec<&str> = row.split(' ').collect();
        let cycle: u32 = words[0].parse().unwrap();
        let mut combs = 0;
        let is = (0..16u8).map(|value| {
            let mut chip = Chip::new();
            chip.at(50, RESP0, 0);
            chip.at(10, HMP0, value << 4);
            let before = places(&chip.line(), 1)[0] as i32;
            chip.at(cycle % 76, HMOVE, 0);
            let [now, next] = [chip.rest(), chip.rest()].map(|line| line[..8].iter().all(|c| *c == 0));
            // Written in the last cycle of a line it is for the next one.
            assert!(!next || cycle == 75, "{cycle}");
            combs += (now || next) as u32;
            chip.line();
            places(&chip.line(), 1)[0] as i32 - before
        });
        let is: Vec<i32> = is.collect();
        assert_eq!(combs, if row.ends_with('*') { 16 } else { 0 }, "comb after cycle {cycle}");
        let want: Vec<i32> = words[1..17].iter().map(|w| w.parse().unwrap()).collect();
        if is != want {
            println!("{cycle}: {is:?}, not {want:?}");
            wrong += 1;
        }
    }
    assert_eq!(wrong, 0);
}

/// Where something is that was reset at the end of a cycle: 3 dots a cycle from the 68 that aren't seen on, and then what it takes to begin. All that come
/// too early begin at the same place.
#[test]
fn begins_where_it_was_reset() {
    for (register, show, colour, delay, early) in [(RESP0, (GRP0, 0x80), 1, 5, 3), (RESP0 + 2, (ENAM0, 2), 1, 4, 2), (RESBL, (ENABL, 2), 3, 4, 2)] {
        for cycle in 3..76 {
            let mut chip = Chip::new();
            chip.at(6, GRP0, 0);
            chip.at(6, show.0, show.1);
            chip.at(cycle, register, 0);
            chip.line();
            let want = if 3 * cycle < 68 { early } else { (3 * cycle as usize - 68 + delay) % 160 };
            assert_eq!(places(&chip.line(), colour), [want], "register {register:x} in cycle {cycle}");
        }
    }
}

#[test]
fn copies_and_sizes() {
    for (kind, want) in [(0, &[0][..]), (1, &[0, 16]), (2, &[0, 32]), (3, &[0, 16, 32]), (4, &[0, 64]), (6, &[0, 32, 64])] {
        let mut chip = Chip::new();
        chip.at(30, RESP0, 0);
        chip.at(30, NUSIZ0, kind);
        chip.line();
        let at = 90 - 68 + 5;
        assert_eq!(places(&chip.line(), 1), want.iter().map(|x| at + x).collect::<Vec<_>>(), "{kind}");
    }
    // Two and four times as wide: these begin a dot later.
    for (kind, wide) in [(5, 2), (7, 4)] {
        let mut chip = Chip::new();
        chip.at(30, RESP0, 0);
        chip.at(30, NUSIZ0, kind);
        chip.at(30, GRP0, 0xA0);
        chip.line();
        let at = 90 - 68 + 6;
        let want: Vec<_> = (at..at + wide).chain(at + 2 * wide..at + 3 * wide).collect();
        assert_eq!(places(&chip.line(), 1), want, "{kind}");
    }
    // Missiles.
    for size in 0..4 {
        let mut chip = Chip::new();
        chip.at(30, GRP0, 0);
        chip.at(30, RESP0 + 2, 0);
        chip.at(31, ENAM0, 2);
        chip.at(31, NUSIZ0, size << 4);
        chip.line();
        let at = 90 - 68 + 4;
        assert_eq!(places(&chip.line(), 1), (at..at + (1 << size)).collect::<Vec<_>>(), "{size}");
    }
}

/// The first copy is never drawn in the line in which it was reset, the others are.
#[test]
fn a_reset_draws_only_the_copies() {
    let mut chip = Chip::new();
    chip.at(10, NUSIZ0, 1);
    chip.line();
    chip.at(40, RESP0, 0);
    let at = 120 - 68 + 5;
    assert_eq!(places(&chip.rest(), 1).into_iter().filter(|x| *x >= at).collect::<Vec<_>>(), [at + 16]);
    assert_eq!(places(&chip.line(), 1), [at, at + 16]);
}

/// A missile that is locked to its player isn't seen, and then begins in the player's middle.
#[test]
fn a_missile_comes_from_the_middle() {
    for (kind, begins, wide) in [(0, 27, 1), (5, 28, 2), (7, 28, 4)] {
        let mut chip = Chip::new();
        chip.at(30, NUSIZ0, kind);
        chip.at(30, RESP0, 0);
        chip.at(40, ENAM0, 2);
        chip.at(40, RESMP0, 2);
        chip.at(40, GRP0, 0);
        assert!(places(&chip.line(), 1).is_empty());
        chip.line();
        chip.at(5, RESMP0, 0);
        let at = places(&chip.line(), 1);
        // The player's fifth dot holds it as long as it is drawn.
        assert!(at.len() == 1 && (begins + 4 * wide..=begins + 5 * wide).contains(&at[0]), "{kind}: {at:?}");
    }
}

#[test]
fn the_playfield() {
    for control in 0..2 {
        let mut chip = Chip::new();
        chip.at(5, CTRLPF, control);
        chip.at(5, GRP0, 0);
        chip.at(5, GRP1, 0);
        // The first and the last one of each: PF0 from bit 4 on, PF1 from bit 7 down, PF2 from bit 0 on.
        chip.at(5, PF0, 0x10);
        chip.at(5, PF1, 0x81);
        chip.at(5, PF2, 0x81);
        chip.line();
        let blocks: Vec<usize> = places(&chip.line(), 3).chunks(4).map(|c| c[0] / 4).collect();
        let half = [0, 4, 11, 12, 19];
        let mut want: Vec<usize> = half.iter().copied().chain(if control == 0 { half.map(|b| b + 20) } else { half.map(|b| 39 - b) }).collect();
        want.sort();
        assert_eq!(blocks, want, "{control}");
    }
    // As a score: each half in the colour of its player.
    let mut chip = Chip::new();
    for (register, value) in [(CTRLPF, 2), (GRP0, 0), (GRP1, 0), (PF2, 0xFF)] {
        chip.at(5, register, value);
    }
    chip.line();
    let line = chip.line();
    assert_eq!((line[79], line[79 + 80]), (1, 2));
}

#[test]
fn who_is_in_front() {
    for (control, want) in [(0, 1), (4, 3)] {
        let mut chip = Chip::new();
        for (register, value) in [(CTRLPF, control), (PF0, 0xFF), (PF1, 0xFF), (PF2, 0xFF), (RESP0, 0), (RESP0 + 1, 0)] {
            chip.at(20, register, value);
        }
        chip.line();
        let line = chip.line();
        assert!(line.iter().filter(|c| **c != 3).count() == (want == 1) as usize, "{control}");
    }
}

/// Every pair that can meet has its bit, until they are forgotten; what isn't shown by VBLANK doesn't meet.
#[test]
fn who_has_met_whom() {
    let all = [(GRP0, 0x80), (GRP1, 0x80), (ENAM0, 2), (ENAM0 + 1, 2), (ENABL, 2), (PF1, 0xFF)];
    let pairs = [
        // Of players, missiles, ball and playfield in the order of `all`: where it is read, and the bit.
        (2, 1, 0, 0x80), (2, 0, 0, 0x40), (3, 0, 1, 0x80), (3, 1, 1, 0x40), (0, 5, 2, 0x80), (0, 4, 2, 0x40), (1, 5, 3, 0x80), (1, 4, 3, 0x40),
        (2, 5, 4, 0x80), (2, 4, 4, 0x40), (3, 5, 5, 0x80), (3, 4, 5, 0x40), (4, 5, 6, 0x80), (0, 1, 7, 0x80), (2, 3, 7, 0x40),
    ];
    for (one, other, register, bit) in pairs {
        let mut chip = Chip::new();
        chip.at(5, GRP0, 0);
        chip.at(5, GRP1, 0);
        // All in a place, before anything is seen: there they are two or three dots from the left, and the playfield is moved to them.
        for r in RESP0..=RESBL {
            chip.at(10, r, 0);
        }
        // Players begin one dot later.
        chip.at(20, HMP0, 0x10);
        chip.at(20, HMP0 + 1, 0x10);
        chip.at(0, HMOVE, 0);
        chip.at(40, CXCLR, 0);
        for i in [one, other] {
            let (r, value) = all[i];
            chip.at(50, if r == PF1 { PF0 } else { r }, value);
        }
        (0..2).for_each(|_| _ = chip.line());
        let met: Vec<u8> = (0..8).map(|r| chip.tia.read_met(r)).collect();
        let mut want = [0; 8];
        want[register] = bit;
        assert_eq!(met, want, "{one} {other}");
        chip.tia.write(CXCLR, 0);
        assert!((0..8).all(|r| chip.tia.read_met(r) == 0));
        chip.tia.write(VBLANK, 2);
        chip.line();
        chip.tia.write(CXCLR, 0);
        chip.line();
        assert!((0..8).all(|r| chip.tia.read_met(r) == 0), "{one} {other}: unseen");
    }
}

/// Written to the other player what was written last comes into view: two pictures a line for free.
#[test]
fn a_late_picture() {
    let mut chip = Chip::new();
    chip.at(30, RESP0, 0);
    chip.at(30, VDELP0, 1);
    chip.at(31, GRP0, 0xFF);
    chip.at(32, GRP1, 0);
    chip.at(33, GRP0, 0x81);
    chip.line();
    assert_eq!(places(&chip.line(), 1).len(), 8);
    chip.at(32, GRP1, 0);
    chip.line();
    assert_eq!(places(&chip.line(), 1).len(), 2);
    chip.at(32, REFP0, 8);
    chip.at(32, VDELP0, 0);
    chip.at(32, GRP0, 0x80);
    chip.line();
    assert_eq!(places(&chip.line(), 1), [90 - 68 + 5 + 7]);
}
