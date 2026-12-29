//! One way through everything that is in a state, for writing and for reading.

use alloc::vec::Vec;

pub enum Io<'a> {
    Write(&'a mut Vec<u8>),
    Read(&'a [u8]),
}

impl Io<'_> {
    pub fn number(&mut self, n: &mut i32) -> Option<()> {
        match self {
            Io::Write(out) => out.extend(n.to_le_bytes()),
            Io::Read(from) => {
                let (first, rest) = from.split_first_chunk()?;
                (*n, *from) = (i32::from_le_bytes(*first), rest);
            }
        }
        Some(())
    }

    pub fn list<T: Keep>(&mut self, list: &mut Vec<T>) -> Option<()> {
        let mut n = list.len() as i32;
        self.number(&mut n)?;
        if let Io::Read(from) = self {
            list.clear();
            // Each takes some bytes: no more are made than there can be.
            list.resize_with(usize::try_from(n).ok().filter(|n| *n <= from.len())?, T::default);
        }
        list.iter_mut().try_for_each(|t| t.keep(self))
    }
}

pub trait Keep: Default {
    fn keep(&mut self, io: &mut Io) -> Option<()>;
}

/// A struct of numbers that can be kept.
macro_rules! numbers {
    ($(#[$about:meta])* $name:ident { $($(#[$doc:meta])* $field:ident),* $(,)? }) => {
        $(#[$about])*
        #[derive(Clone, Copy, Debug, Default)]
        pub struct $name { $($(#[$doc])* pub $field: i32),* }

        impl $crate::keep::Keep for $name {
            fn keep(&mut self, io: &mut $crate::keep::Io) -> Option<()> {
                $(io.number(&mut self.$field)?;)*
                Some(())
            }
        }
    };
}
pub(crate) use numbers;
