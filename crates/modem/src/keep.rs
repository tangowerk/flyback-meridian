//! Fields as bytes and back, each struct in one place for both ways.

use alloc::{collections::VecDeque, vec::Vec};

pub enum Keeper<'a> {
    Out(Vec<u8>),
    In(&'a [u8]),
    /// There was too little, or something that can't be.
    Bad,
}

impl Keeper<'_> {
    pub fn refuse_if(&mut self, bad: bool) {
        if bad && !matches!(self, Keeper::Out(_)) {
            *self = Keeper::Bad;
        }
    }
}

pub trait Keep {
    fn keep(&mut self, k: &mut Keeper);
}

macro_rules! numbers {
    ($($t:ty)*) => {$(
        impl Keep for $t {
            fn keep(&mut self, k: &mut Keeper) {
                match k {
                    Keeper::Out(out) => out.extend(self.to_le_bytes()),
                    Keeper::In(rest) => match rest.split_first_chunk() {
                        Some((now, more)) => (*self, *rest) = (<$t>::from_le_bytes(*now), more),
                        None => *k = Keeper::Bad,
                    },
                    Keeper::Bad => (),
                }
            }
        }
    )*};
}
numbers!(u8 u16 u32 u64);

impl Keep for bool {
    fn keep(&mut self, k: &mut Keeper) {
        let mut n = *self as u8;
        n.keep(k);
        k.refuse_if(n > 1);
        *self = n == 1;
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
        if is {
            self.get_or_insert_default().keep(k);
        } else {
            *self = None;
        }
    }
}

impl Keep for Vec<u8> {
    fn keep(&mut self, k: &mut Keeper) {
        let mut n = self.len() as u32;
        n.keep(k);
        match k {
            Keeper::Out(out) => out.extend(&*self),
            Keeper::In(rest) => match rest.split_at_checked(n as usize) {
                Some((now, more)) => (*self, *rest) = (now.into(), more),
                None => *k = Keeper::Bad,
            },
            Keeper::Bad => (),
        }
    }
}

impl Keep for VecDeque<u8> {
    fn keep(&mut self, k: &mut Keeper) {
        let mut all: Vec<u8> = core::mem::take(self).into();
        all.keep(k);
        *self = all.into();
    }
}
