//! The whole machine as bytes and back. Every struct names its fields once, in `kept!`, for both ways: one that is forgotten doesn't
//! compile. Without a sum and a version: whoever keeps states adds these.

use alloc::{boxed::Box, vec::Vec};

use crate::Amiga;
use crate::board::{Board, CLOCKS, Change, LINES, Taken};
use crate::cpu::{Cpu, Flags};

enum Way<'a> {
    Out(Vec<u8>),
    In(&'a [u8]),
}

pub(crate) struct Keeper<'a> {
    way: Way<'a>,
    /// There was too little, or something that can't be.
    bad: bool,
    /// Which kind of state it is: 0 before a disk could be fast, 1 before tracks had a length, 2 now, 3 the same with a modem.
    pub(crate) version: u8,
    /// Not in a mark: there it is kept by its pages, see [`Amiga::memory`].
    pub(crate) has_memory: bool,
}

impl Keeper<'_> {
    /// Like a list of them, but at once: it is the memory, most of a state.
    pub(crate) fn words(&mut self, words: &mut Vec<u16>) {
        let mut n = words.len();
        n.keep(self);
        match &mut self.way {
            Way::Out(out) => {
                let from = out.len();
                out.resize(from + 2 * n, 0);
                out[from..].as_chunks_mut::<2>().0.iter_mut().zip(&*words).for_each(|(b, w)| *b = w.to_le_bytes());
            }
            Way::In(rest) => match rest.split_at_checked(n.saturating_mul(2)) {
                Some((now, more)) => {
                    words.resize(n, 0);
                    words.iter_mut().zip(now.as_chunks::<2>().0).for_each(|(w, b)| *w = u16::from_le_bytes(*b));
                    *rest = more;
                }
                None => self.bad = true,
            },
        }
    }

    fn bytes<const N: usize>(&mut self, bytes: &mut [u8; N]) {
        match &mut self.way {
            Way::Out(out) => out.extend(*bytes),
            Way::In(rest) => match rest.split_first_chunk::<N>() {
                Some((now, more)) => (*bytes, *rest) = (*now, more),
                None => self.bad = true,
            },
        }
    }

    pub(crate) fn reads(&self) -> bool {
        matches!(self.way, Way::In(_))
    }

    pub(crate) fn refuse_if(&mut self, bad: bool) {
        self.bad |= bad;
    }
}

pub(crate) trait Keep {
    fn keep(&mut self, k: &mut Keeper);
}

macro_rules! numbers {
    ($($t:ty)*) => {$(
        impl Keep for $t {
            // Small rather than quick: hundreds of fields.
            #[inline(never)]
            fn keep(&mut self, k: &mut Keeper) {
                let mut bytes = self.to_le_bytes();
                k.bytes(&mut bytes);
                *self = Self::from_le_bytes(bytes);
            }
        }
    )*};
}
numbers!(u8 i16 u16 i32 u32 i64 u64 f32);

impl Keep for usize {
    fn keep(&mut self, k: &mut Keeper) {
        let mut n = *self as u64;
        n.keep(k);
        *self = n as usize;
    }
}

impl Keep for bool {
    fn keep(&mut self, k: &mut Keeper) {
        let mut n = *self as u8;
        n.keep(k);
        *self = n != 0;
    }
}

impl<T: Keep, const N: usize> Keep for [T; N] {
    fn keep(&mut self, k: &mut Keeper) {
        self.iter_mut().for_each(|t| t.keep(k));
    }
}

impl<T: Keep + Default> Keep for Option<T> {
    fn keep(&mut self, k: &mut Keeper) {
        let mut is = self.is_some();
        is.keep(k);
        if !is {
            *self = None;
        } else {
            self.get_or_insert_default().keep(k);
        }
    }
}

impl<T: Keep + Default + Clone> Keep for Vec<T> {
    fn keep(&mut self, k: &mut Keeper) {
        let mut n = self.len();
        n.keep(k);
        // Nothing takes less than a byte.
        if let Way::In(rest) = &k.way {
            let bad = n > rest.len();
            k.bad |= bad;
            if bad {
                return;
            }
            self.clear();
            self.resize(n, T::default());
        }
        self.iter_mut().for_each(|t| t.keep(k));
    }
}

/// The fields of a struct; behind `;` those that aren't kept.
macro_rules! kept {
    ($t:ty { $($field:ident)* $(; $($not:ident)*)? }) => {
        impl $crate::state::Keep for $t {
            fn keep(&mut self, k: &mut $crate::state::Keeper) {
                let Self { $($field,)* $($($not: _,)*)? } = self;
                $($crate::state::Keep::keep($field, k);)*
            }
        }
    };
}
pub(crate) use kept;

/// An enum without anything in it, in an order that never changes.
macro_rules! kept_kinds {
    ($t:ty { $($kind:ident)* }) => {
        impl $crate::state::Keep for $t {
            fn keep(&mut self, k: &mut $crate::state::Keeper) {
                let all = [$(Self::$kind),*];
                let mut n = all.iter().position(|s| s == self).unwrap_or(0) as u8;
                $crate::state::Keep::keep(&mut n, k);
                k.refuse_if(n as usize >= all.len());
                *self = all.get(n as usize).copied().unwrap_or_default();
            }
        }
    };
}
pub(crate) use kept_kinds;

impl Keep for Taken {
    fn keep(&mut self, k: &mut Keeper) {
        let mut code = match *self {
            Taken::Free => [0, 0],
            Taken::Slot(n) => [1, n],
            Taken::Copper => [2, 0],
            Taken::Blitter => [3, 0],
            Taken::Cpu => [4, 0],
            Taken::Blocked => [5, 0],
        };
        code.keep(k);
        *self = match code[0] {
            0 => Taken::Free,
            1 => Taken::Slot(code[1]),
            2 => Taken::Copper,
            3 => Taken::Blitter,
            4 => Taken::Cpu,
            _ => Taken::Blocked,
        };
    }
}

/// The processor alone, for other machines that have one.
impl Cpu {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut k = Keeper { way: Way::Out(Vec::new()), bad: false, version: NOW, has_memory: true };
        self.clone().keep(&mut k);
        match k.way {
            Way::Out(out) => out,
            Way::In(_) => Vec::new(),
        }
    }

    /// From the start of `bytes`, and how many it took.
    pub fn from_bytes(bytes: &[u8]) -> Option<(Self, usize)> {
        let mut k = Keeper { way: Way::In(bytes), bad: false, version: NOW, has_memory: true };
        let mut new = Self::new();
        new.keep(&mut k);
        match k.way {
            Way::In(rest) if !k.bad => Some((new, bytes.len() - rest.len())),
            _ => None,
        }
    }
}

kept!(Flags { x n z v c });
kept!(Change { at reg value });

impl Keep for Board {
    fn keep(&mut self, k: &mut Keeper) {
        let size = self.memory.len();
        self.keep_chips(k);
        if k.version >= WITH_CABLE {
            // This machine may have none any more.
            let mut other = None;
            let cable = if self.cable.is_some() { &mut self.cable } else { &mut other };
            cable.get_or_insert_default().keep_all(k);
            if k.reads() {
                self.cable_changed();
            }
        }
        k.refuse_if(self.memory.len() != size || self.h > CLOCKS || self.v >= LINES || !self.lists_fit());
    }
}

/// The version that [`Amiga::save`] writes, and the one of a machine with a modem.
pub const NOW: u8 = 2;
pub const WITH_CABLE: u8 = 3;

impl Amiga {
    /// [`NOW`] or [`WITH_CABLE`].
    pub fn version(&self) -> u8 {
        if self.board.cable.is_some() { WITH_CABLE } else { NOW }
    }

    /// All but the ROM and the disks.
    pub fn save(&self) -> Vec<u8> {
        self.save_as(self.version())
    }

    /// The same behind what is in `out`, but without the memory and without a copy of the machine. For [`Amiga::back_to`].
    pub fn mark(&mut self, out: Vec<u8>) -> Vec<u8> {
        let mut k = Keeper { way: Way::Out(out), bad: false, version: self.version(), has_memory: false };
        // Written with what it has: nothing changes in it.
        self.cpu.keep(&mut k);
        self.board.keep(&mut k);
        let Way::Out(out) = k.way else { unreachable!() };
        out
    }

    /// This machine goes back to its own mark. The memory is still to be put back. False: it is none any more.
    pub fn back_to(&mut self, mark: &[u8]) -> bool {
        let mut k = Keeper { way: Way::In(mark), bad: false, version: self.version(), has_memory: false };
        self.cpu.keep(&mut k);
        self.board.keep(&mut k);
        matches!(k.way, Way::In([])) && !k.bad
    }

    /// The memory, and for each [`PAGE`](crate::board::PAGE) of it whether it was written since the one who looks at it set that to 0.
    pub fn memory(&mut self) -> (&mut [u16], &mut [u8]) {
        (&mut self.board.memory, &mut self.board.touched)
    }

    fn save_as(&self, version: u8) -> Vec<u8> {
        let mut k = Keeper { way: Way::Out(Vec::with_capacity(self.board.memory_size() + (64 << 10))), bad: false, version, has_memory: true };
        // It is read only here, but both ways are one.
        let mut copy = self.clone();
        copy.cpu.keep(&mut k);
        copy.board.keep(&mut k);
        let Way::Out(out) = k.way else { unreachable!() };
        out
    }

    /// The same machine as it was then, with the ROM and the disks that are in this one. `None`: it isn't one, or of a machine with
    /// another memory. `version`: up to [`WITH_CABLE`]. The modem is as new if there was none.
    pub fn restored(&self, state: &[u8], version: u8) -> Option<Amiga> {
        let mut k = Keeper { way: Way::In(state), bad: false, version, has_memory: true };
        let mut new = self.clone();
        new.board.touched.fill(1);
        new.board.cable = new.board.cable.map(|_| Box::default());
        new.cpu.keep(&mut k);
        new.board.keep(&mut k);
        let whole = matches!(k.way, Way::In([]));
        (whole && !k.bad).then_some(new)
    }
}

const _: fn(&mut Cpu, &mut Keeper) = Cpu::keep;

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::NOW;
    use crate::{Amiga, Config};

    /// When all tracks were of one length it wasn't said, and the place of the head was one in bytes.
    #[test]
    fn older_states_are_read() {
        let mut amiga = Amiga::new(Config::default(), &[0; 0x40000]);
        amiga.board.drives[0].insert(Some(vec![7; crate::DISK_SIZE].into()));
        [0x7F, 0x77].into_iter().for_each(|lines| amiga.board.drives_hear(lines));
        (0..3).for_each(|_| amiga.run_picture());
        let (old, new) = (amiga.save_as(1), amiga.save());
        // Two drives.
        assert_eq!(old.len() + 1 + 2 * 8, new.len());
        assert!(amiga.restored(&old, 1).unwrap().save() == new && amiga.restored(&new, NOW).unwrap().save() == new);
        assert!(amiga.restored(&old, NOW).is_none() && amiga.restored(&new, 1).is_none());
    }
}
