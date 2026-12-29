//! What the stream consists of.

use crate::Sample;
use alloc::vec::Vec;

/// No event is longer.
pub const LONGEST: usize = 256 << 10;

/// What a mode's pictures look like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shape {
    pub width: u16,
    pub height: u16,
    /// Only every other line is shown at a time.
    pub interlaced: bool,
    /// From one picture to the next, interlaced from one field to the next.
    pub period_ns: u32,
    /// Of a screen with 4:3, in ten thousandths: how much of its width and height the picture takes, in the middle.
    pub wide: u16,
    pub high: u16,
}

/// Which lines of the picture a vsync brought to the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    All,
    /// 0, 2, 4 ...
    Upper,
    /// 1, 3, 5 ...
    Lower,
}

impl Field {
    /// The first line, and from one to the next.
    pub fn lines(self) -> (usize, usize) {
        match self {
            Field::All => (0, 1),
            Field::Upper => (0, 2),
            Field::Lower => (1, 2),
        }
    }
}

/// How it went, by the device's own count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct End {
    /// Pictures (fields) that were on the screen, and those of them that aren't in the stream.
    pub shown: u32,
    pub dropped: u32,
    /// Samples that went to the jack, and their `Sum`.
    pub samples: u64,
    pub sum: u64,
}

/// `at` is always the number of a sample: the one that was to be heard at that moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event<'a> {
    /// From here on; the screen is black until the first picture.
    Mode { at: u64, shape: Shape },
    /// Something new is on the screen since this vsync; its lines follow, and then `Done`.
    Picture { at: u64, time_us: u64, seq: u32, field: Field },
    /// The next lines, packed (`Packer`).
    Lines { lines: u16, data: &'a [u8] },
    /// The picture is whole, or (false) it was gone before all of it was packed. What came of it still counts for the next one.
    Done(bool),
    /// Samples as in `Sample`. What isn't there between two of them was silence, as after a change of the mode.
    Sound { at: u64, data: &'a [u8] },
    Silence { at: u64, count: u32 },
    /// The last one.
    End(End),
}

/// Not a stream of this version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nonsense;

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (now, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*now)
    }

    fn byte(&mut self) -> Option<u8> {
        self.bytes().map(|[b]| b)
    }

    fn yes(&mut self) -> Option<bool> {
        self.byte().filter(|b| *b < 2).map(|b| b == 1)
    }

    fn short(&mut self) -> Option<u16> {
        self.bytes().map(u16::from_le_bytes)
    }

    fn number(&mut self) -> Option<u32> {
        self.bytes().map(u32::from_le_bytes)
    }

    fn long(&mut self) -> Option<u64> {
        self.bytes().map(u64::from_le_bytes)
    }

    fn rest(&mut self) -> &'a [u8] {
        core::mem::take(&mut self.0)
    }
}

impl<'a> Event<'a> {
    /// Appends it, with its length.
    pub fn write(&self, out: &mut Vec<u8>) {
        let start = out.len();
        out.extend([0; 4]);
        match self {
            Event::Mode { at, shape } => {
                out.push(1);
                out.extend(at.to_le_bytes());
                out.extend(shape.width.to_le_bytes());
                out.extend(shape.height.to_le_bytes());
                out.push(shape.interlaced as u8);
                out.extend(shape.period_ns.to_le_bytes());
                out.extend(shape.wide.to_le_bytes());
                out.extend(shape.high.to_le_bytes());
            }
            Event::Picture { at, time_us, seq, field } => {
                out.push(2);
                out.extend(at.to_le_bytes());
                out.extend(time_us.to_le_bytes());
                out.extend(seq.to_le_bytes());
                out.push(match field {
                    Field::All => 0,
                    Field::Upper => 1,
                    Field::Lower => 2,
                });
            }
            Event::Lines { lines, data } => {
                out.push(3);
                out.extend(lines.to_le_bytes());
                out.extend(*data);
            }
            Event::Done(whole) => out.extend([4, *whole as u8]),
            Event::Sound { at, data } => {
                out.push(5);
                out.extend(at.to_le_bytes());
                out.extend(*data);
            }
            Event::Silence { at, count } => {
                out.push(6);
                out.extend(at.to_le_bytes());
                out.extend(count.to_le_bytes());
            }
            Event::End(end) => {
                out.push(7);
                out.extend(end.shown.to_le_bytes());
                out.extend(end.dropped.to_le_bytes());
                out.extend(end.samples.to_le_bytes());
                out.extend(end.sum.to_le_bytes());
            }
        }
        let len = (out.len() - start - 4) as u32;
        out[start..start + 4].copy_from_slice(&len.to_le_bytes());
    }

    /// Kind and fields, as `take` gives them.
    pub fn read(message: &'a [u8]) -> Result<Self, Nonsense> {
        let mut r = Reader(message);
        Self::parse(&mut r).filter(|_| r.0.is_empty()).ok_or(Nonsense)
    }

    fn parse(r: &mut Reader<'a>) -> Option<Self> {
        Some(match r.byte()? {
            1 => {
                let at = r.long()?;
                let shape = Shape { width: r.short()?, height: r.short()?, interlaced: r.yes()?, period_ns: r.number()?, wide: r.short()?, high: r.short()? };
                let pixels = shape.width as usize * shape.height as usize;
                let is_sane = (1..=crate::MOST_PIXELS).contains(&pixels) && (5_000_000..200_000_000).contains(&shape.period_ns);
                let fits = |part: u16| (1..=10_000).contains(&part);
                (is_sane && fits(shape.wide) && fits(shape.high)).then_some(Event::Mode { at, shape })?
            }
            2 => Event::Picture { at: r.long()?, time_us: r.long()?, seq: r.number()?, field: match r.byte()? {
                0 => Field::All,
                1 => Field::Upper,
                2 => Field::Lower,
                _ => return None,
            } },
            3 => Event::Lines { lines: r.short()?, data: r.rest() },
            4 => Event::Done(r.yes()?),
            5 => Event::Sound { at: r.long()?, data: Some(r.rest()).filter(|d| d.len().is_multiple_of(4))? },
            6 => Event::Silence { at: r.long()?, count: r.number()? },
            7 => Event::End(End { shown: r.number()?, dropped: r.number()?, samples: r.long()?, sum: r.long()? }),
            _ => return None,
        })
    }
}

/// The first event in `input`, and how many bytes it takes. `Ok(None)`: more has to come.
pub fn take(input: &[u8]) -> Result<Option<(Event<'_>, usize)>, Nonsense> {
    let Some((head, rest)) = input.split_first_chunk() else { return Ok(None) };
    let len = u32::from_le_bytes(*head) as usize;
    if !(1..=LONGEST).contains(&len) {
        return Err(Nonsense);
    }
    rest.get(..len).map(|message| Event::read(message).map(|e| (e, 4 + len))).transpose()
}

/// Of samples in their order, to compare what was played with what was recorded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sum(pub u64);

impl Sum {
    pub fn add(&mut self, [left, right]: Sample) {
        let sample = (left as u16 as u64) << 16 | right as u16 as u64 | 1 << 32;
        self.0 = (self.0 ^ sample).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(23);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let shape = Shape { width: 720, height: 576, interlaced: true, period_ns: 20_000_000, wide: 10_000, high: 7500 };
        let end = End { shown: 5, dropped: 1, samples: 1 << 40, sum: !0 };
        let events = [
            Event::Mode { at: 3, shape }, Event::Picture { at: 1 << 33, time_us: 9, seq: 7, field: Field::Lower }, Event::Lines { lines: 3, data: &[1, 2, 3] }, Event::Done(true), Event::Done(false),
            Event::Sound { at: 5, data: &[1, 2, 3, 4] }, Event::Silence { at: 6, count: 48 }, Event::End(end),
        ];
        let mut all = Vec::new();
        events.iter().for_each(|e| e.write(&mut all));
        let mut rest = &all[..];
        for event in events {
            let (got, n) = take(rest).unwrap().unwrap();
            assert_eq!(got, event);
            for cut in 0..n {
                assert_eq!(take(&rest[..cut]), Ok(None));
                // One that says it is shorter than it is.
                if (5..n).contains(&cut) && !matches!(event, Event::Lines { .. } | Event::Sound { .. }) {
                    assert_eq!(Event::read(&rest[4..cut]), Err(Nonsense));
                }
            }
            rest = &rest[n..];
        }
        assert!(rest.is_empty());
    }

    #[test]
    fn nonsense_is_no_event() {
        for bad in [&[0, 0, 0, 0][..], &[1, 0, 0, 0, 99], &[0xFF; 8], &[2, 0, 0, 0, 4, 2], &[12, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3]] {
            assert_eq!(take(bad), Err(Nonsense), "{bad:?}");
        }
        let shape = Shape { width: 1281, height: 720, interlaced: false, period_ns: 20_000_000, wide: 1, high: 1 };
        for shape in [shape, Shape { width: 0, ..shape }, Shape { width: 9, period_ns: 0, ..shape }, Shape { width: 9, wide: 0, ..shape }, Shape { width: 9, high: 10_001, ..shape }] {
            let mut out = Vec::new();
            Event::Mode { at: 0, shape }.write(&mut out);
            assert_eq!(take(&out), Err(Nonsense));
        }
    }

    #[test]
    fn a_sum_tells_the_order() {
        let sum = |samples: &[Sample]| {
            let mut sum = Sum::default();
            samples.iter().for_each(|s| sum.add(*s));
            sum
        };
        assert_ne!(sum(&[[1, 2], [3, 4]]), sum(&[[3, 4], [1, 2]]));
        assert_ne!(sum(&[[0, 0]]), sum(&[[0, 0], [0, 0]]));
        assert_ne!(sum(&[[1, 2]]), sum(&[[2, 1]]));
    }
}
