//! Whatever comes from the other side: an error at most, never a panic, nor more memory than a picture needs.

use luneo_beam_record::{Answer, Ask, Event, Field, MOST_PIXELS, Note, Opener, Packer, Player, SECRET, Sealer, Shape, take};

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

/// All events of a stream go into a player, until one of both has enough. Returns how many it took.
fn play(mut data: &[u8]) -> usize {
    let (mut player, mut n) = (Player::default(), 0);
    while let Ok(Some((event, len))) = take(data) {
        assert!(len > 0 && len <= data.len());
        if player.play(&event).is_err() {
            break;
        }
        assert!(player.pixels().len() <= MOST_PIXELS);
        (data, n) = (&data[len..], n + 1);
    }
    n
}

/// Some whole pictures in two modes.
fn stream(dice: &mut Dice) -> Vec<u8> {
    let mut out = Vec::new();
    for interlaced in [false, true] {
        let shape = Shape { width: 40, height: 24, interlaced, period_ns: 20_000_000, wide: 10_000, high: 10_000 };
        Event::Mode { at: 0, shape }.write(&mut out);
        let mut before = vec![0; 40 * 24];
        for seq in 0..6 {
            let field = match (interlaced, seq % 2) {
                (false, _) => Field::All,
                (_, 0) => Field::Upper,
                _ => Field::Lower,
            };
            Event::Picture { at: seq * 960, time_us: seq * 20_000, seq: seq as u32, field }.write(&mut out);
            let (mut packer, mut data) = (Packer::default(), Vec::new());
            let (first, step) = field.lines();
            for y in (first..24).step_by(step) {
                let line: Vec<u32> = (0..40).map(|x| if x < 20 { 0x40_8060 } else { dice.next() as u32 & 0xFF_FFFF }).collect();
                packer.line(&line, &mut before[y * 40..][..40], &mut data);
            }
            packer.flush(&mut data);
            Event::Lines { lines: (24 / step) as u16, data: &data }.write(&mut out);
            Event::Done(true).write(&mut out);
            Event::Sound { at: seq * 960, data: &[7; 960 * 4] }.write(&mut out);
        }
    }
    out
}

#[test]
fn a_damaged_stream_ends() {
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let whole = stream(&mut dice);
    assert_eq!(play(&whole), 2 * (1 + 6 * 4));
    for _ in 0..10_000 {
        let mut data = whole.clone();
        for _ in 0..1 + dice.below(4) {
            let at = dice.below(data.len());
            match dice.below(3) {
                0 => data[at] = dice.next() as u8,
                1 => data.truncate(at + 1),
                _ => {
                    let to = (at + 1 + dice.below(20)).min(data.len() - 1);
                    data.drain(at.min(to)..to);
                }
            }
        }
        play(&data);
    }
    for _ in 0..50_000 {
        let len = dice.below(300);
        play(&dice.bytes(len));
    }
}

#[test]
fn a_picture_has_a_limit() {
    let shape = Shape { width: u16::MAX, height: u16::MAX, interlaced: false, period_ns: 20_000_000, wide: 10_000, high: 10_000 };
    let mut out = Vec::new();
    Event::Mode { at: 0, shape }.write(&mut out);
    assert_eq!(play(&out), 0);
}

#[test]
fn questions_answers_and_notes() {
    let mut dice = Dice(77);
    for a in 0..=u16::MAX {
        let bytes = a.to_le_bytes();
        assert!(Ask::read(bytes).is_ok_and(|ask| ask.write() == bytes) || Ask::read(bytes).is_err());
    }
    for _ in 0..50_000 {
        let len = dice.below(100);
        let bytes = dice.bytes(len);
        if let Some(answer) = Answer::read(&bytes) {
            assert_eq!(answer.write(), bytes);
        }
        let note: [u8; Note::LEN] = dice.bytes(Note::LEN).try_into().unwrap();
        assert!(Note::read(&note).is_none());
    }
}

#[test]
fn nothing_gets_through_the_seal() {
    let mut dice = Dice(5);
    let secret: [u8; SECRET] = dice.bytes(SECRET).try_into().unwrap();
    for _ in 0..3000 {
        let mut sealed = Vec::new();
        Sealer::new(&secret).seal(&dice.bytes(500), &mut sealed);
        let at = dice.below(sealed.len());
        sealed[at] ^= 1 << dice.below(8);
        let mut out = Vec::new();
        // Another length may let it wait for more; it never gives anything out.
        assert!(!matches!(Opener::new(&secret).open(&sealed, &mut out), Ok(1..)) && out.is_empty());
    }
}
