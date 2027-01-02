//! What is in a partition.

use crate::{Bits, Medium, Res, amiga, block, exfat::{self, Exfat}, fat::{self, Fat}, image, read};
use alloc::string::String;

/// Blocks of a root folder that are looked at for the name.
const NAMES: u32 = 64;

/// A file system that is understood here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    Fat(Fat),
    Exfat(Exfat),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Volume {
    /// `FAT32`; empty: nothing that is known.
    pub kind: &'static str,
    pub label: String,
    pub serial: u32,
    pub bytes: u64,
    /// Bytes of a cluster or block; 0: nobody knows.
    pub cluster: u32,
    pub clusters: u32,
    /// Bytes that are free.
    pub free: Option<u64>,
    pub shape: Option<Shape>,
    /// Why it can't be used, or what is odd.
    pub why: String,
}

impl Shape {
    pub async fn used(&self, m: &impl Medium, from: u64) -> Res<Bits> {
        match self {
            Shape::Fat(f) => f.used(m, from).await,
            Shape::Exfat(x) => {
                let (_, root) = x.root(m, from).await?;
                x.used(m, from, &root).await
            }
        }
    }

    pub async fn entries(&self, m: &impl Medium, from: u64, each: impl FnMut(u32, u32)) -> Res<()> {
        match self {
            Shape::Fat(f) => f.entries(m, from, 0, each).await,
            Shape::Exfat(x) => x.entries(m, from, each).await,
        }
    }

    pub fn blocks(&self) -> u64 {
        match self {
            Shape::Fat(f) => f.blocks,
            Shape::Exfat(x) => x.blocks,
        }
    }

    pub fn per_cluster(&self) -> u32 {
        match self {
            Shape::Fat(f) => f.per_cluster,
            Shape::Exfat(x) => x.per_cluster,
        }
    }

    pub fn clusters(&self) -> u32 {
        match self {
            Shape::Fat(f) => f.clusters,
            Shape::Exfat(x) => x.clusters,
        }
    }

    /// Blocks before cluster 2.
    pub fn data(&self) -> u32 {
        match self {
            Shape::Fat(f) => f.data,
            Shape::Exfat(x) => x.data,
        }
    }

    pub fn place(&self, cluster: u32) -> u64 {
        match self {
            Shape::Fat(f) => f.place(cluster),
            Shape::Exfat(x) => x.place(cluster),
        }
    }

    pub fn is_inside(&self, cluster: u32) -> bool {
        match self {
            Shape::Fat(f) => f.is_inside(cluster),
            Shape::Exfat(x) => x.is_inside(cluster),
        }
    }
}

/// `counts`: how much is free is counted, however long that takes. Else it is what the volume says itself, if it does.
pub async fn volume(m: &impl Medium, from: u64, len: u64, counts: bool) -> Res<Volume> {
    let mut v = Volume { bytes: len * 512, ..Volume::default() };
    if len == 0 || from.checked_add(len).is_none_or(|end| end > m.blocks()) {
        v.why = "it is larger than the disk".into();
        return Ok(v);
    }
    let Ok(first) = block(m, from).await else {
        v.why = "its first block can't be read".into();
        return Ok(v);
    };
    // Most of its images have no table, and only count whole tracks then.
    if amiga::is_volume(&first) && let Some(found) = image::partition(m, from, if from == 0 { amiga::whole(len) } else { len }).await? {
        return Ok(Volume { bytes: v.bytes, ..found });
    }
    match (Exfat::read(&first, len), Fat::read(&first, len)) {
        (Some(Ok(x)), _) => {
            (v.kind, v.serial, v.cluster, v.clusters) = ("exFAT", x.serial, x.per_cluster * 512, x.clusters);
            if x.dirty {
                v.why = "somebody was in the middle of a change: part check looks at it".into();
            }
            match x.root(m, from).await {
                Ok((_, root)) => {
                    v.label = exfat::name(&root);
                    // Its map is small.
                    match x.used(m, from, &root).await {
                        Ok(used) => v.free = Some((x.clusters - used.count()) as u64 * v.cluster as u64),
                        Err(why) => v.why = why,
                    }
                }
                Err(why) => v.why = why,
            }
            v.shape = Some(Shape::Exfat(x));
        }
        (Some(Err(why)), _) => (v.kind, v.why) = ("exFAT", why.into()),
        (_, Some(Ok(f))) => {
            (v.kind, v.serial, v.cluster, v.clusters) = (f.kind(), f.serial, f.per_cluster * 512, f.clusters);
            let (at, n) = if f.bits == 32 { (f.place(f.root), f.per_cluster) } else { ((f.reserved + f.copies * f.table_len) as u64, f.root_blocks) };
            let folder = read(m, from + at, n.min(NAMES) as u64).await.unwrap_or_default();
            v.label = fat::label(&folder).map_or_else(|| f.name.clone(), |i| fat::name(&fat::chunks(&folder)[i][..11]));
            let noted = if counts || f.bits != 32 { None } else { f.noted(m, from).await };
            let free = match noted {
                Some(free) => Ok(free),
                None => f.used(m, from).await.map(|used| f.clusters - used.count()),
            };
            match free {
                Ok(free) => v.free = Some(free as u64 * v.cluster as u64),
                Err(why) => v.why = why,
            }
            v.shape = Some(Shape::Fat(f));
        }
        (_, Some(Err(why))) => (v.kind, v.why) = ("FAT", why.into()),
        _ => v.kind = other(m, from, len, &first).await,
    }
    Ok(v)
}

/// What can't be read here, but has a name.
pub(crate) async fn other(m: &impl Medium, from: u64, len: u64, first: &crate::Block) -> &'static str {
    let known = [(3, &b"NTFS    "[..], "NTFS"), (32, b"NXSB", "APFS"), (0, b"LUKS", "LUKS"), (3, b"-FVE-FS-", "BitLocker"), (3, b"ReFS", "ReFS"), (3, b"HPFS", "HPFS"), (0, b"XFSB", "XFS")];
    if let Some((.., kind)) = known.iter().find(|(at, text, _)| first[*at..].starts_with(text)) {
        return kind;
    }
    let is = async |at: u64, place: usize, text: &[u8]| len > at && matches!(block(m, from + at).await, Ok(b) if b[place..].starts_with(text));
    if is(2, 56, &[0x53, 0xEF]).await {
        "ext4"
    } else if is(2, 0, b"H+").await || is(2, 0, b"HX").await {
        "HFS+"
    } else if is(2, 0, b"BD").await {
        "HFS"
    } else if is(128, 64, b"_BHRfS_M").await {
        "Btrfs"
    } else if is(64, 1, b"CD001").await {
        "ISO 9660"
    } else if len >= 8 && matches!(block(m, from + 7).await, Ok(b) if b[502..].starts_with(b"SWAPSPACE2")) {
        "Linux swap"
    } else {
        ""
    }
}

/// How a serial number is written.
pub fn serial(n: u32) -> String {
    if n == 0 { String::new() } else { alloc::format!("{:04X}-{:04X}", n >> 16, n & 0xFFFF)}
}
