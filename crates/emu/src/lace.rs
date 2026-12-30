//! Machines that make a picture of two fields, one after the other, each with every other line. A TV set shows them so if its signal has two fields,
//! too: then nothing of it is lost, and nothing trembles more than it did on the machine itself.
//!
//! The guest puts the lines of a field into a whole picture, between those of the field before ([`weave`]). So it doesn't matter which field of the
//! signal comes next: each one finds its own lines there, the newest that there are. If machine and signal begin with different ones, or a picture
//! comes too late, one field is seen twice or not at all, and the next is right again. Stills of it have all lines.
//!
//! When the signal changes is decided here, too ([`Lace`]).

/// Which lines of the whole picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The first, the third and so on.
    Upper,
    Lower,
}

/// Spreads the lines of a field, which are the first half of `picture`, over all of it. Those between them come from `before`, a whole picture whose
/// lines there are the newest; without one each line is there twice.
pub fn weave(picture: &mut [u32], width: usize, field: Field, before: Option<&[u32]>) {
    let lower = (field == Field::Lower) as usize;
    // From below: a line's new place never is that of one that is still to be moved.
    for y in (0..picture.len() / width / 2).rev() {
        let (own, other) = (2 * y + lower, 2 * y + 1 - lower);
        picture.copy_within(y * width..(y + 1) * width, own * width);
        match before {
            Some(before) => picture[other * width..][..width].copy_from_slice(&before[other * width..][..width]),
            None => picture.copy_within(own * width..(own + 1) * width, other * width),
        }
    }
}

/// So many pictures in the new way, one after the other, before the signal changes: at first, and if there was a change not long ago, and another one
/// before that. A TV set needs a moment for each. In between there is nothing wrong to be seen: both ways fit into both signals.
const STEADY: [u32; 3] = [10, 100, 500];
/// After so many without a change one of them is forgotten.
const CALM: u32 = 1500;
/// As often the same field again is no second field. A machine that waits for its hard disk shows the last one so long.
const STILL: u32 = 100;

/// Whether the signal should have two fields.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lace {
    on: bool,
    last: Option<Field>,
    /// Pictures that say something else than `on`.
    other: u32,
    still: u32,
    /// Changes not long ago, and pictures since the last one.
    changes: usize,
    calm: u32,
    /// How long the last picture was.
    ticks: u32,
}

impl Lace {
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// The machine has made one more picture, with this field or a whole one.
    pub fn picture(&mut self, field: Option<Field>) {
        self.calm += 1;
        if self.calm >= CALM {
            (self.calm, self.changes) = (0, self.changes.saturating_sub(1));
        }
        let last = core::mem::replace(&mut self.last, field);
        self.still = if field.is_some() && field == last { self.still + 1 } else { 0 };
        let says = match (last, field) {
            (_, None) => Some(false),
            (Some(a), Some(b)) if a != b => Some(true),
            _ => (self.still >= STILL).then_some(false),
        };
        match says {
            Some(now) if now != self.on => self.other += 1,
            Some(_) => self.other = 0,
            None => {}
        }
        if self.other >= STEADY[self.changes.min(STEADY.len() - 1)] {
            *self = Self { on: !self.on, other: 0, changes: (self.changes + 1).min(STEADY.len() - 1), calm: 0, ..*self };
        }
    }

    /// Pictures are left out, or it goes back: what comes next isn't the field after the last one.
    pub fn jumps(&mut self) {
        (self.last, self.still) = (None, 0);
    }

    /// Nobody wants two fields. Later it is as if there had never been any.
    pub fn off(&mut self) {
        *self = Self { ticks: self.ticks, ..Self::default() };
    }

    /// How long the last two pictures were: one of two fields is a line longer, and nobody's clock should follow that.
    pub fn two(&mut self, ticks: u32, field: Option<Field>) -> u32 {
        let last = core::mem::replace(&mut self.ticks, ticks);
        // Anything else than a line isn't of the same picture.
        if field.is_some() && last.abs_diff(ticks) < ticks / 100 { last + ticks } else { 2 * ticks }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Field::{Lower, Upper};
    use alloc::vec::Vec;

    fn run(lace: &mut Lace, pictures: impl IntoIterator<Item = Option<Field>>) -> Vec<usize> {
        let mut changes = Vec::new();
        for (i, field) in pictures.into_iter().enumerate() {
            let before = lace.is_on();
            lace.picture(field);
            if lace.is_on() != before {
                changes.push(i);
            }
        }
        changes
    }

    fn fields(n: usize) -> impl Iterator<Item = Option<Field>> {
        (0..n).map(|i| Some(if i % 2 == 0 { Upper } else { Lower }))
    }

    fn whole(n: usize) -> impl Iterator<Item = Option<Field>> {
        core::iter::repeat_n(None, n)
    }

    #[test]
    fn each_field_gets_its_lines() {
        // Three lines of a field, two pixels wide: ten times the number of the picture, and the line of the field.
        let own = |n: u32| (0..3u32).flat_map(move |y| [10 * n + y; 2]).chain([99; 6]).collect::<Vec<u32>>();
        let lines = |p: &[u32]| p.chunks(2).map(|l| (l[0] == l[1]).then_some(l[0]).unwrap()).collect::<Vec<_>>();
        let mut first = own(1);
        weave(&mut first, 2, Upper, None);
        assert_eq!(lines(&first), [10, 10, 11, 11, 12, 12]);
        let mut second = own(2);
        weave(&mut second, 2, Lower, Some(&first));
        assert_eq!(lines(&second), [10, 20, 11, 21, 12, 22]);
        let mut third = own(3);
        weave(&mut third, 2, Upper, Some(&second));
        assert_eq!(lines(&third), [30, 20, 31, 21, 32, 22]);
        // The same field again: the others are still the newest.
        let mut again = own(4);
        weave(&mut again, 2, Upper, Some(&third));
        assert_eq!(lines(&again), [40, 20, 41, 21, 42, 22]);
        let mut alone = own(5);
        weave(&mut alone, 2, Lower, None);
        assert_eq!(lines(&alone), [50, 50, 51, 51, 52, 52]);
    }

    #[test]
    fn it_changes_after_some_steady_fields() {
        let mut lace = Lace::default();
        assert_eq!(run(&mut lace, whole(500).chain(fields(400))), [510]);
        assert!(lace.is_on());
        // Much later it goes as fast.
        run(&mut lace, fields(4000));
        assert_eq!(run(&mut lace, whole(50)), [9]);
    }

    #[test]
    fn nobody_makes_a_storm_of_it() {
        // Ten minutes of any rhythm.
        for half in [1, 2, 3, 5, 9, 10, 11, 25, 50, 99, 100, 101, 250, 499, 500, 501, 1000] {
            let mut lace = Lace::default();
            let changes = run(&mut lace, (0..30_000).map(|i| (i / half % 2 == 0).then_some(if i % 2 == 0 { Upper } else { Lower })));
            let least = changes.windows(2).map(|w| w[1] - w[0]).min().unwrap_or(usize::MAX);
            assert!(least >= 100 && changes.len() <= 2 + 30_000 / 500, "{half}: {} changes, {least}", changes.len());
            if half < 10 {
                assert!(changes.is_empty(), "{half}");
            }
        }
    }

    #[test]
    fn one_field_alone_is_a_whole_picture() {
        let mut lace = Lace::default();
        assert_eq!(run(&mut lace, core::iter::repeat_n(Some(Upper), 5000)), []);
        // A machine that waits for its disk for a second goes on with two.
        let mut lace = Lace::default();
        let waits = fields(100).chain(core::iter::repeat_n(Some(Lower), 60)).chain(fields(100));
        assert_eq!(run(&mut lace, waits), [10]);
        assert_eq!(run(&mut lace, core::iter::repeat_n(Some(Upper), 5000)).len(), 1);
    }

    #[test]
    fn going_back_says_nothing() {
        let mut lace = Lace::default();
        run(&mut lace, fields(50));
        for _ in 0..1000 {
            lace.jumps();
        }
        assert!(lace.is_on() && run(&mut lace, fields(50)).is_empty());
        lace.off();
        assert!(!lace.is_on());
        assert_eq!(run(&mut lace, fields(50)), [10]);
    }

    #[test]
    fn two_fields_last_as_long_as_two_fields() {
        let (long, short) = (227 * 313, 227 * 312);
        let mut lace = Lace::default();
        assert_eq!(lace.two(long, None), 2 * long);
        assert_eq!(lace.two(short, Some(Lower)), long + short);
        assert_eq!(lace.two(long, Some(Upper)), long + short);
        assert_eq!(lace.two(short, Some(Lower)), long + short);
        assert_eq!(lace.two(long, None), 2 * long);
        // The first of another machine.
        assert_eq!(Lace::default().two(long, Some(Upper)), 2 * long);
    }
}
