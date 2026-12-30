//! Whether pictures of later are shown at all: not in a game that they take too much time of. It is said once, and tried again when the game starts
//! the next time, or when somebody sets it anew.

use crate::ask::{CanGoBack, Ran};

/// So many pictures are looked at together, and so many of them may be late, or without one ahead for lack of time. A few always are, while
/// something is loaded or another game is drawn anew.
const LOOK: u32 = 100;
const FEW: u32 = 10;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ahead {
    off: Option<Off>,
    seen: u32,
    missed: u32,
}

/// Why it is off although somebody wants it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Off {
    NoTime,
    NoRoom,
    /// The machine can't go back, or not with this in its drives.
    Never,
}

impl Ahead {
    /// How many pictures to ask for if `set` are set.
    pub fn wanted(&self, set: usize) -> u32 {
        if self.off.is_some() { 0 } else { set as u32 }
    }

    /// A picture wasn't done when the TV set wanted it.
    pub fn is_late(&mut self) {
        self.missed += 1;
    }

    /// After a picture for which some ahead were wanted. The reason if it is off from now on.
    pub fn done(&mut self, ran: &Ran) -> Option<Off> {
        if self.off.is_some() {
            return None;
        }
        self.seen += 1;
        self.missed += ran.is_short as u32;
        self.off = match ran.can {
            CanGoBack::Never => Some(Off::Never),
            CanGoBack::NoRoom => Some(Off::NoRoom),
            _ if self.missed > FEW => Some(Off::NoTime),
            _ => None,
        };
        if self.seen >= LOOK {
            (self.seen, self.missed) = (0, 0);
        }
        self.off
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_late_ones_are_no_reason() {
        let (good, short) = (Ran { can: CanGoBack::Yes, ahead: 1, ..Ran::default() }, Ran { can: CanGoBack::Yes, is_short: true, ..Ran::default() });
        let mut ahead = Ahead::default();
        for i in 0..1000 {
            assert_eq!(ahead.done(if i % 20 == 0 { &short } else { &good }), None);
        }
        assert_eq!(ahead.wanted(2), 2);
        // Now they are.
        let off = (1..=LOOK).find(|_| ahead.done(&short).is_some());
        assert_eq!((off, ahead.wanted(2)), (Some(FEW + 1), 0));
        assert_eq!(ahead.done(&short), None, "it is said once");
        ahead = Ahead::default();
        assert_eq!(ahead.wanted(1), 1);
        (0..=FEW).for_each(|_| ahead.is_late());
        assert_eq!(ahead.done(&good), Some(Off::NoTime));
    }

    #[test]
    fn some_never_can() {
        for (can, off) in [(CanGoBack::Never, Off::Never), (CanGoBack::NoRoom, Off::NoRoom)] {
            assert_eq!(Ahead::default().done(&Ran { can, ..Ran::default() }), Some(off));
        }
        assert_eq!(Ahead::default().done(&Ran::default()), None);
    }
}
