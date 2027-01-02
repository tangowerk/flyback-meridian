//! Which blocks of a disk have something in them: a copy needn't read the others.

use crate::{Bits, Medium, Part, Res, Shape, Sort, Table, volume::volume};
use alloc::vec::Vec;

/// Where no partition is, so many blocks at the beginning and at the end count all the same: there are bootloaders, and the second table of a GPT.
const EDGE: u64 = 2048;

enum What {
    All,
    Nothing,
    /// Clusters, those in use with a 1.
    Clusters(Shape, Bits),
}

struct Area {
    from: u64,
    len: u64,
    what: What,
}

/// A disk or a part of it, seen like this.
pub struct Areas {
    pub from: u64,
    pub len: u64,
    /// Blocks where no partition is, and that count as empty for that.
    pub apart: u64,
    list: Vec<Area>,
}

impl Areas {
    /// Every block of it.
    pub fn whole(from: u64, len: u64) -> Self {
        Self { from, len, apart: 0, list: Vec::from([Area { from, len, what: What::All }]) }
    }

    /// `part`: only that one. Whatever isn't understood counts as used.
    pub async fn of(m: &impl Medium, table: &Table, part: Option<&Part>) -> Res<Self> {
        let (from, len) = part.map_or((0, m.blocks()), |p| (p.from, p.len));
        let mut all = Self { from, len, apart: 0, list: Vec::new() };
        // Without a partition nobody knows what it is there for, and an Amiga may keep something of its own between them.
        if table.doubt.is_some() || table.parts.is_empty() || part.is_none() && table.sort == Sort::Rigid {
            return Ok(Self::whole(from, len));
        }
        let parts: Vec<&Part> = part.map_or_else(|| table.parts.iter().collect(), |p| Vec::from([p]));
        for p in parts {
            all.volume(m, p).await?;
        }
        if part.is_none() && table.sort != Sort::None {
            for (from, len) in table.gaps() {
                let edge = EDGE.min(len / 2);
                if len > 2 * EDGE {
                    all.list.push(Area { from: from + edge, len: len - 2 * edge, what: What::Nothing });
                }
            }
        }
        all.close();
        Ok(all)
    }

    async fn volume(&mut self, m: &impl Medium, p: &Part) -> Res<()> {
        let v = volume(m, p.from, p.len, false).await?;
        // With a fault in it its map may be wrong, too.
        let Some(shape) = v.shape.filter(|_| v.why.is_empty()) else { return Ok(()) };
        let mut used = shape.used(m, p.from).await?;
        // If its tables differ the other one may be right.
        if let Shape::Fat(f) = &shape && f.copies > 1 {
            f.entries(m, p.from, 1, |n, e| if n >= 2 && e != 0 { used.set(n - 2, true); }).await?;
        }
        let len = shape.clusters() as u64 * shape.per_cluster() as u64;
        self.list.push(Area { from: p.from + shape.data() as u64, len, what: What::Clusters(shape, used) });
        Ok(())
    }

    /// What lies between them is all used.
    fn close(&mut self) {
        self.list.retain(|a| a.len > 0);
        self.list.sort_by_key(|a| a.from);
        let (mut at, mut all) = (self.from, Vec::new());
        for a in core::mem::take(&mut self.list) {
            // Two that lie over each other: a table that makes no sense.
            if a.from < at || a.from + a.len > self.from + self.len {
                continue;
            }
            if a.from > at {
                all.push(Area { from: at, len: a.from - at, what: What::All });
            }
            at = a.from + a.len;
            all.push(a);
        }
        self.apart = all.iter().filter(|a| matches!(a.what, What::Nothing)).map(|a| a.len).sum();
        if at < self.from + self.len {
            all.push(Area { from: at, len: self.from + self.len - at, what: What::All });
        }
        self.list = all;
    }

    /// From this block of the disk on: whether it is used, and how many more are the same, `most` at most. 0: it is the end.
    pub fn next(&self, at: u64, most: u64) -> (bool, u64) {
        let i = self.list.partition_point(|a| a.from + a.len <= at);
        let Some(a) = self.list.get(i) else { return (false, 0) };
        let left = (a.from + a.len - at).min(most);
        match &a.what {
            What::All => (true, left),
            What::Nothing => (false, left),
            What::Clusters(shape, used) => {
                let per = shape.per_cluster() as u64;
                let into = at - a.from;
                let first = (into / per) as u32;
                let is = used.get(first);
                let (mut n, mut c) = (per - into % per, first + 1);
                while n < left && used.get(c) == is {
                    n += per;
                    c += 1;
                }
                (is, n.min(left))
            }
        }
    }

    /// Blocks with something in them.
    pub fn used(&self) -> u64 {
        self.list.iter().map(|a| match &a.what {
            What::All => a.len,
            What::Nothing => 0,
            What::Clusters(shape, used) => used.count() as u64 * shape.per_cluster() as u64,
        }).sum()
    }

    /// Whether it is the same as before in all that says what is used.
    pub fn is_same(&self, other: &Self) -> bool {
        self.list.len() == other.list.len() && self.list.iter().zip(&other.list).all(|(a, b)| (a.from, a.len) == (b.from, b.len) && match (&a.what, &b.what) {
            (What::Clusters(s, a), What::Clusters(t, b)) => s == t && a == b,
            (What::All, What::All) | (What::Nothing, What::Nothing) => true,
            _ => false,
        })
    }
}
