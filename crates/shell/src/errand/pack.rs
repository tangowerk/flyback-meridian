//! Values as bytes, little endian. `get` believes nothing: `None` for all that `put` can't have written, and memory only for what is really there.

use alloc::{string::String, vec::Vec};
use core::net::{Ipv4Addr, SocketAddrV4};

pub struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        self.0.split_off(..n)
    }

    fn some(&mut self) -> Option<&'a [u8]> {
        let n = u32::get(self)?;
        self.take(n as usize)
    }
}

pub trait Pack: Sized {
    fn put(&self, out: &mut Vec<u8>);
    fn get(from: &mut Bytes) -> Option<Self>;

    fn packed(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.put(&mut out);
        out
    }

    /// All of it, and nothing more.
    fn whole(bytes: &[u8]) -> Option<Self> {
        let mut from = Bytes(bytes);
        Self::get(&mut from).filter(|_| from.0.is_empty())
    }
}

macro_rules! numbers {
    ($($t:ident as $wide:ident)*) => { $(impl Pack for $t {
        fn put(&self, out: &mut Vec<u8>) {
            out.extend((*self as $wide).to_le_bytes());
        }

        fn get(from: &mut Bytes) -> Option<Self> {
            $wide::from_le_bytes(from.take(size_of::<$wide>())?.try_into().ok()?).try_into().ok()
        }
    })* };
}
numbers!(u8 as u8 u16 as u16 i16 as i16 u32 as u32 i32 as i32 u64 as u64 usize as u64 char as u32);

impl Pack for bool {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(*self as u8);
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        u8::get(from).map(|b| b != 0)
    }
}

impl Pack for () {
    fn put(&self, _: &mut Vec<u8>) {}

    fn get(_: &mut Bytes) -> Option<Self> {
        Some(())
    }
}

/// Bytes in one go. `Vec<u8>` takes the way of all lists, one after the other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Raw(pub Vec<u8>);

impl Pack for Raw {
    fn put(&self, out: &mut Vec<u8>) {
        (self.0.len() as u32).put(out);
        out.extend_from_slice(&self.0);
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        from.some().map(|b| Self(b.into()))
    }
}

impl Pack for String {
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u32).put(out);
        out.extend_from_slice(self.as_bytes());
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        from.some().and_then(|b| core::str::from_utf8(b).ok()).map(Self::from)
    }
}

impl<T: Pack> Pack for Vec<T> {
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u32).put(out);
        self.iter().for_each(|one| one.put(out));
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        let n = u32::get(from)? as usize;
        // Each has a byte at least, so nobody gets much memory for a few of them.
        (n <= from.0.len()).then(|| (0..n).map(|_| T::get(from)).collect())?
    }
}

impl<T: Pack> Pack for alloc::boxed::Box<T> {
    fn put(&self, out: &mut Vec<u8>) {
        (**self).put(out);
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        T::get(from).map(Self::new)
    }
}

impl<T: Pack> Pack for Option<T> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_some().put(out);
        self.iter().for_each(|one| one.put(out));
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        if bool::get(from)? { T::get(from).map(Some) } else { Some(None) }
    }
}

impl<T: Pack, E: Pack> Pack for Result<T, E> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_ok().put(out);
        match self {
            Ok(one) => one.put(out),
            Err(why) => why.put(out),
        }
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        if bool::get(from)? { T::get(from).map(Ok) } else { E::get(from).map(Err) }
    }
}

macro_rules! tuples {
    ($($($t:ident)*;)*) => { $(#[allow(non_snake_case)] impl<$($t: Pack),*> Pack for ($($t,)*) {
        fn put(&self, out: &mut Vec<u8>) {
            let ($($t,)*) = self;
            $($t.put(out);)*
        }

        fn get(from: &mut Bytes) -> Option<Self> {
            Some(($($t::get(from)?,)*))
        }
    })* };
}
tuples!(A B; A B C;);

impl<T: Pack + Copy + Default, const N: usize> Pack for [T; N] {
    fn put(&self, out: &mut Vec<u8>) {
        self.iter().for_each(|one| one.put(out));
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        let mut all = [T::default(); N];
        for one in &mut all {
            *one = T::get(from)?;
        }
        Some(all)
    }
}

impl Pack for Ipv4Addr {
    fn put(&self, out: &mut Vec<u8>) {
        self.to_bits().put(out);
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        u32::get(from).map(Self::from_bits)
    }
}

impl Pack for SocketAddrV4 {
    fn put(&self, out: &mut Vec<u8>) {
        (*self.ip(), self.port()).put(out);
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        <(Ipv4Addr, u16)>::get(from).map(|(ip, port)| Self::new(ip, port))
    }
}

macro_rules! structs {
    ($($t:ident { $($f:ident),* })*) => { $(impl Pack for $t {
        fn put(&self, out: &mut Vec<u8>) {
            $(self.$f.put(out);)*
        }

        fn get(from: &mut Bytes) -> Option<Self> {
            Some(Self { $($f: Pack::get(from)?),* })
        }
    })* };
}
pub(super) use structs;

/// Each kind with its number.
macro_rules! enums {
    ($($t:ident { $($n:literal $v:ident $(($($a:ident),*))? $({$($f:ident),*})?;)* })*) => { $(impl Pack for $t {
        fn put(&self, out: &mut Vec<u8>) {
            match self {
                $($t::$v $(($($a),*))? $({$($f),*})? => {
                    out.push($n);
                    $($($a.put(out);)*)?
                    $($($f.put(out);)*)?
                })*
                #[allow(unreachable_patterns)]
                _ => out.push(255),
            }
        }

        fn get(from: &mut Bytes) -> Option<Self> {
            Some(match u8::get(from)? {
                $($n => {
                    $($(let $a = Pack::get(from)?;)*)?
                    $($(let $f = Pack::get(from)?;)*)?
                    $t::$v $(($($a),*))? $({$($f),*})?
                })*
                _ => return None,
            })
        }
    })* };
}
pub(super) use enums;
