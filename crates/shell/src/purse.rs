//! What scripts keep in memory, all of them together, however deep they are inside each other: a failed allocation would stop the device.

use crate::{text, work::Res};
use alloc::{format, rc::Rc, string::String, vec::Vec};
use core::cell::Cell;

/// Bytes, by and large.
const MOST: usize = 4 << 20;
/// Of these what values and functions may have: there is always enough left to forget one.
const MOST_KEPT: usize = MOST / 8 * 7;
/// Bytes of one value, and of the words of one command.
pub const MOST_TEXT: usize = 256 << 10;
/// What a name or a word needs beside its letters.
pub const EACH: usize = 100;

#[derive(Clone, Default)]
pub struct Purse(Rc<Cell<usize>>);

/// A part of it, until it is dropped.
#[derive(Default)]
pub struct Held {
    purse: Purse,
    bytes: usize,
}

impl Purse {
    pub fn take(&self, bytes: usize) -> Res<Held> {
        let mut held = Held { purse: self.clone(), bytes: 0 };
        held.more(bytes)?;
        Ok(held)
    }

    /// For what stays after its line.
    pub fn keep(&self, bytes: usize) -> Res<Held> {
        if self.0.get() + bytes > MOST_KEPT { Err(full()) } else { self.take(bytes) }
    }
}

fn full() -> String {
    format!("too much text: all values together have {}", text::size(MOST_KEPT as u64))
}

impl Held {
    pub fn more(&mut self, bytes: usize) -> Res<()> {
        let all = self.purse.0.get() + bytes;
        if all > MOST {
            return Err(full());
        }
        self.purse.0.set(all);
        self.bytes += bytes;
        Ok(())
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.purse.0.set(self.purse.0.get() - self.bytes);
    }
}

/// Something with its part of the purse.
pub struct Kept<T> {
    pub it: T,
    _held: Held,
}

impl<T> Kept<T> {
    pub fn new(it: T, held: Held) -> Rc<Self> {
        Rc::new(Self { it, _held: held })
    }
}

/// `$1`, `$2` ...
#[derive(Clone, Default)]
pub struct Args {
    all: Option<Rc<Kept<Vec<String>>>>,
    /// So many are gone.
    from: usize,
}

impl Args {
    pub fn new(purse: &Purse, all: Vec<String>) -> Res<Self> {
        let held = purse.take(all.iter().map(|a| a.len() + EACH).sum())?;
        Ok(Self { all: Some(Kept::new(all, held)), from: 0 })
    }

    pub fn list(&self) -> &[String] {
        self.all.as_ref().map_or(&[], |a| &a.it[self.from..])
    }

    pub fn shift(&mut self, n: usize) {
        self.from += n.min(self.list().len());
    }
}
