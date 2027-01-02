//! Whether all is in order with a volume: chains that cross or break off, clusters that nobody has, tables that differ. It only reads.

use crate::{Medium, Res, exfat, read, tree::{BROKEN, Chains, END, items}, volume::Shape};
use crate::Bits;
use alloc::{format, string::String, vec::Vec};

/// What is told one by one; the others are counted.
const TOLD: usize = 20;
/// Folders that wait to be looked at, and bytes of one.
const WAITING: usize = 100_000;
const LARGEST: usize = 16 << 20;
const PIECE: u32 = 128;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub files: u32,
    pub folders: u32,
    pub faults: Vec<String>,
    /// Faults beyond those.
    pub more: u32,
    /// Bytes that are taken, and by nobody.
    pub lost: u64,
}

impl Report {
    pub fn is_good(&self) -> bool {
        self.faults.is_empty() && self.lost == 0
    }

    fn tell(&mut self, why: String) {
        if self.faults.len() < TOLD { self.faults.push(why) } else { self.more += 1 }
    }
}

/// `step`: how many things were looked at, now and then.
pub async fn check(m: &impl Medium, from: u64, shape: &Shape, mut step: impl FnMut(u32)) -> Res<Report> {
    let mut r = Report::default();
    let (mut used, root) = match shape {
        Shape::Fat(f) => {
            if f.copies == 2 {
                let (mut at, mut differ) = (0, false);
                while at < f.table_len {
                    let n = PIECE.min(f.table_len - at);
                    let (a, b) = (read(m, from + (f.reserved + at) as u64, n as u64).await?, read(m, from + (f.reserved + f.table_len + at) as u64, n as u64).await?);
                    differ |= a != b;
                    at += n;
                }
                if differ {
                    r.tell("its two tables differ".into());
                }
            }
            let mut used = Bits::new(f.clusters)?;
            f.entries(m, from, 0, |n, e| {
                if n >= 2 && e != 0 && e != crate::fat::BAD {
                    used.set(n - 2, true);
                }
            }).await?;
            (used, f.root)
        }
        Shape::Exfat(x) => {
            let start = read(m, from, 12).await?;
            if start[11 * 512..].as_chunks::<4>().0.iter().any(|s| u32::from_le_bytes(*s) != exfat::sum(&start[..11 * 512])) {
                r.tell("its first blocks are damaged".into());
            }
            if x.dirty {
                r.tell("somebody was in the middle of a change".into());
            }
            let (_, root) = x.root(m, from).await?;
            (x.used(m, from, &root).await?, x.root)
        }
    };
    let mut seen = Bits::new(shape.clusters())?;
    let chains = Chains::new(m, shape, from);
    // Where a folder begins, its length, and whether it is in one piece.
    type Place = Option<(u32, u64, bool)>;
    let mut waiting: Vec<(String, Place)> = Vec::from([(String::new(), (root != 0).then_some((root, 0, false)))]);
    let mut count = 0;
    while let Some((path, place)) = waiting.pop() {
        let folder = match (place, shape) {
            (None, Shape::Fat(f)) => read(m, from + (f.reserved + f.copies * f.table_len) as u64, f.root_blocks as u64).await?,
            (None, _) => Vec::new(),
            (Some((first, size, straight)), _) => {
                // The root folder: all others were followed where they stand.
                let chain = if path.is_empty() {
                    follow(&chains, &mut seen, &mut r, "/", first, None, straight).await?
                } else {
                    Vec::new()
                };
                let mut bytes = Vec::new();
                let (mut at, mut n) = (first, 0);
                while shape.is_inside(at) && bytes.len() < LARGEST && (size == 0 || (bytes.len() as u64) < size) {
                    bytes.extend(read(m, from + shape.place(at), shape.per_cluster() as u64).await?);
                    at = if straight { at + 1 } else { chains.next(at).await? };
                    n += 1;
                    // One that goes round has been told already.
                    if n > seen.len() || path.is_empty() && n as usize >= chain.len() {
                        break;
                    }
                }
                bytes
            }
        };
        for item in items(shape, &folder) {
            count += 1;
            if count % 64 == 0 {
                step(count);
            }
            let name = if item.counts { format!("{path}/{}", item.name) } else { item.name.clone() };
            if matches!(shape, Shape::Fat(_)) && !item.counts {
                continue;
            }
            match (item.counts, item.is_folder) {
                (true, true) => r.folders += 1,
                (true, _) => r.files += 1,
                _ => {}
            }
            if item.first == 0 {
                if item.size > 0 || item.is_folder && matches!(shape, Shape::Fat(_)) {
                    r.tell(format!("{name}: has no contents"));
                }
                continue;
            }
            let size = (!item.is_folder || matches!(shape, Shape::Exfat(_))).then_some(item.size);
            let before = r.faults.len() + r.more as usize;
            follow(&chains, &mut seen, &mut r, &name, item.first, size, item.straight).await?;
            let is_whole = r.faults.len() + r.more as usize == before;
            if item.is_folder && item.counts && is_whole {
                if waiting.len() >= WAITING {
                    return Err("it has too many folders to be checked here".into());
                }
                waiting.push((name, Some((item.first, size.unwrap_or(0), item.straight))));
            }
        }
    }
    let (mut lost, mut open) = (0u64, 0u64);
    for i in 0..seen.len() {
        match (used.set(i, false), seen.get(i)) {
            (true, false) => lost += 1,
            (false, true) => open += 1,
            _ => {}
        }
    }
    let cluster = shape.per_cluster() as u64 * 512;
    r.lost = lost * cluster;
    if open > 0 {
        r.tell(format!("{open} clusters count as free, and files have them"));
    }
    Ok(r)
}

/// Marks a chain. `size`: what it has to have room for. The chain itself only where nothing is wrong with it.
async fn follow<M: Medium>(chains: &Chains<'_, M>, seen: &mut Bits, r: &mut Report, name: &str, first: u32, size: Option<u64>, straight: bool) -> Res<Vec<u32>> {
    let shape = chains.shape;
    let cluster = shape.per_cluster() as u64 * 512;
    let needed = size.map(|s| s.div_ceil(cluster));
    let (mut at, mut all, mut n) = (first, Vec::new(), 0u64);
    loop {
        if !shape.is_inside(at) {
            r.tell(format!("{name}: its chain breaks off"));
            return Ok(Vec::new());
        }
        if seen.set(at - 2, true) {
            r.tell(format!("{name}: has clusters that another one has, too"));
            return Ok(Vec::new());
        }
        n += 1;
        if size.is_none() {
            all.push(at);
        }
        if straight {
            if needed.is_some_and(|needed| n >= needed) {
                return Ok(all);
            }
            at += 1;
            continue;
        }
        match chains.next(at).await? {
            END => break,
            BROKEN => {
                r.tell(format!("{name}: its chain breaks off"));
                return Ok(Vec::new());
            }
            next => at = next,
        }
    }
    if let Some(needed) = needed
        && (n < needed || n > needed && needed > 0 && matches!(shape, Shape::Fat(_)))
    {
        r.tell(format!("{name}: is {} than its folder says", if n < needed { "shorter" } else { "longer" }));
    }
    Ok(all)
}
