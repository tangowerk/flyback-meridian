//! How people name a disk, a partition or an image, and how its blocks are read and written.

use crate::{errand::{self, Favour}, path, work::{Ctx, Res}};
use alloc::{format, string::{String, ToString}, vec::Vec};
use flyback_home::{BlockDeed, Platter};
use flyback_zip::crc;
use flyback_platter::{Areas, Medium, Part, Sort, Table, Volume, volume::volume};

/// What the card is called, whatever its number.
const CARD: &str = "card";

#[derive(Clone)]
enum Kind {
    Disk(u32),
    Image(String),
}

#[derive(Clone)]
pub struct Source {
    pub ctx: Ctx,
    kind: Kind,
    blocks: u64,
    bytes: u64,
}

impl Source {
    pub fn disk(ctx: &Ctx, d: &Platter) -> Self {
        Self { ctx: ctx.clone(), kind: Kind::Disk(d.number), blocks: d.blocks, bytes: d.blocks * 512 }
    }

    async fn deed(&self, deed: BlockDeed) -> Res<Vec<u8>> {
        let Kind::Disk(number) = self.kind else { return Err("that is for disks".into()) };
        self.ctx.world(move |w| w.platter(number, &deed)).await.map_err(|why| why.to_string())
    }

    pub fn is(&self, other: &Self) -> bool {
        matches!((&self.kind, &other.kind), (Kind::Disk(a), Kind::Disk(b)) if a == b)
    }

    /// It is somebody else's again, and what is on it is looked at anew.
    pub async fn give_back(&self) -> Res<()> {
        match &self.kind {
            Kind::Disk(_) => self.deed(BlockDeed::GiveBack).await.map(drop),
            Kind::Image(path) => {
                self.store().await?;
                self.patch(path, 0, Vec::new()).await
            }
        }
    }

    async fn patch(&self, path: &str, from: u64, data: Vec<u8>) -> Res<()> {
        let path = String::from(path);
        self.ctx.world(move |w| w.patch(&path, from, &data)).await.map_err(|why| why.to_string())
    }

    /// Asks the person, and then it may be written.
    pub async fn ask(&self, what: String) -> Res<()> {
        let favour = match &self.kind {
            Kind::Disk(number) => Favour::Takes(*number, what),
            Kind::Image(path) => Favour::Alters(path.clone(), what),
        };
        errand::favour(&self.ctx, favour).await
    }
}

impl Medium for Source {
    fn blocks(&self) -> u64 {
        self.blocks
    }

    fn is_image(&self) -> bool {
        matches!(self.kind, Kind::Image(_))
    }

    async fn read(&self, at: u64, count: u32) -> Res<Vec<u8>> {
        let len = count as usize * 512;
        let mut all = Vec::new();
        while all.len() < len {
            let some = match &self.kind {
                Kind::Disk(_) => self.deed(BlockDeed::Read { at: at + all.len() as u64 / 512, count: (len - all.len()) as u32 / 512 }).await?,
                Kind::Image(path) => self.ctx.read(path, at * 512 + all.len() as u64, len - all.len()).await?,
            };
            if some.is_empty() {
                // Some images end in the middle of a block.
                all.resize(len, 0);
            }
            if all.is_empty() { all = some } else { all.extend(some) }
        }
        Ok(all)
    }

    async fn write(&self, at: u64, data: Vec<u8>) -> Res<()> {
        /// So much at once goes into a file: a game beside it has the card in between.
        const PIECE: usize = 16 << 10;
        let Kind::Image(path) = &self.kind else { return self.deed(BlockDeed::Write { at, data }).await.map(drop) };
        // Some end in the middle of a block.
        let left = self.bytes.saturating_sub(at * 512).min(data.len() as u64) as usize;
        for (piece, i) in data[..left].chunks(PIECE).zip(0..) {
            self.patch(path, at * 512 + i * PIECE as u64, piece.to_vec()).await?;
        }
        Ok(())
    }

    async fn store(&self) -> Res<()> {
        let Kind::Image(path) = &self.kind else { return self.deed(BlockDeed::Store).await.map(drop) };
        let path = path.clone();
        self.ctx.world(move |w| w.settle(&path)).await.map_err(|why| why.to_string())
    }
}

/// A disk, a partition of it or an image.
pub struct Place {
    pub source: Source,
    /// As people write it.
    pub name: String,
    pub device: String,
    pub bytes: u64,
    pub table: Table,
    /// `None`: all of it.
    pub part: Option<Part>,
    /// Where its files are.
    pub folder: String,
    pub locked: String,
    /// As in `Platter`.
    pub volumes: Vec<(String, u64)>,
    /// A sum over where its table is: another disk as large, or the same one changed, has another one.
    pub mark: u32,
}

fn word(d: &Platter) -> String {
    if d.number == 0 { CARD.into() } else { d.number.to_string() }
}

/// Its folder, if Flyback has one for what begins there.
fn folder(d: &Platter, from: u64) -> String {
    d.volumes.iter().find(|v| v.1 == from && !v.0.is_empty()).map_or(String::new(), |v| path::join("/usb", &v.0))
}

impl Place {
    /// Whether that names a disk or a partition; else it is a file.
    pub async fn is_disk(ctx: &Ctx, typed: &str) -> bool {
        let whole = ctx.whole(typed);
        let name = path::inside(&whole, "/usb").unwrap_or(typed).trim_matches('/');
        let number = typed.rsplit_once(':').filter(|(_, n)| n.parse::<u32>().is_ok()).map_or(typed, |p| p.0);
        ctx.now(|w| w.platters()).await.iter().any(|d| word(d).eq_ignore_ascii_case(number) || d.volumes.iter().any(|v| !v.0.is_empty() && path::same(&v.0, name)))
    }

    /// The name of all of it.
    pub fn word(&self) -> &str {
        match &self.part {
            Some(p) if p.number > 0 => self.name.rsplit_once(':').map_or(&self.name, |p| p.0),
            _ => &self.name,
        }
    }

    pub fn number(&self) -> u32 {
        if let Kind::Disk(n) = self.source.kind { n } else { 0 }
    }

    /// The image is for an Amiga, whose disks are called like this.
    pub fn is_amiga(&self) -> bool {
        self.table.sort == Sort::Rigid || self.name.to_ascii_lowercase().ends_with(".hdf")
    }

    /// What of it is used. `all`: each block counts.
    pub async fn areas(&self, all: bool) -> Res<Areas> {
        let part = self.part.as_ref().filter(|p| p.number > 0);
        if all {
            let (from, len) = part.map_or((0, self.source.blocks()), |p| (p.from, p.len));
            return Ok(Areas::whole(from, len));
        }
        Areas::of(&self.source, &self.table, part).await.map_err(|why| format!("{}: {why}", self.name))
    }

    pub async fn find(ctx: &Ctx, typed: &str) -> Res<Self> {
        let all = ctx.now(|w| w.platters()).await;
        let (disk, number) = match typed.rsplit_once(':') {
            Some((disk, n)) if !disk.is_empty() && let Ok(n) = n.parse::<u32>() => (disk, Some(n)),
            _ => (typed, None),
        };
        let wrong = |why: String| format!("{typed}: {why}");
        if let Some(d) = all.iter().find(|d| word(d).eq_ignore_ascii_case(disk)) {
            let place = Self::on(Source::disk(ctx, d), word(d), d, number).await;
            return place.map_err(wrong);
        }
        // What Flyback calls one of its volumes.
        let whole = ctx.whole(typed);
        let name = path::inside(&whole, "/usb").unwrap_or(typed).trim_matches('/');
        for d in all.iter().filter(|_| !name.is_empty()) {
            if let Some((_, from)) = d.volumes.iter().find(|v| path::same(&v.0, name)) {
                let mut place = Self::on(Source::disk(ctx, d), word(d), d, None).await.map_err(wrong)?;
                let part = place.table.parts.iter().find(|p| p.from == *from).cloned();
                place.take(part);
                place.folder = folder(d, *from);
                return Ok(place);
            }
        }
        let found = match ctx.look(&whole).await? {
            Some(f) => Some((f, None)),
            None if number.is_some() => ctx.look(&ctx.whole(disk)).await?.map(|f| (f, number)),
            None => None,
        };
        let Some((found, number)) = found else {
            return Err(wrong("there is no such disk, and no file. part alone shows what there is".into()));
        };
        if found.is_folder() {
            return Err(wrong("that is a folder, and no image of a disk".into()));
        }
        let size = found.entry.size;
        let source = Source { ctx: ctx.clone(), kind: Kind::Image(found.path.clone()), blocks: size.div_ceil(512), bytes: size };
        if size < 512 {
            return Err(wrong("that is too small for an image of a disk".into()));
        }
        let d = Platter { number: 0, name: String::new(), blocks: source.blocks, volumes: Vec::new(), locked: if super::copy::is_packed(&found.path) { "it is packed, and only read: gunzip makes an image of it".into() } else { String::new() } };
        let mut place = Self::on(source, path::shown(&found.path), &d, number).await.map_err(wrong)?;
        place.bytes = size;
        Ok(place)
    }

    async fn on(source: Source, name: String, d: &Platter, number: Option<u32>) -> Res<Self> {
        /// An MBR, a GPT with all its entries, the usual place of an RDB.
        const TABLE: u64 = 34;
        let table = Table::of(&source).await?;
        // Without a table there are counts of a file system soon, which change with every file.
        let blocks = if table.sort == Sort::None { 1 } else { TABLE.min(source.blocks) };
        let mark = crc(!0, &source.read(0, blocks as u32).await?);
        let mut place = Self { mark, bytes: source.blocks * 512, source, name, device: d.name.clone(), table, part: None, folder: String::new(), locked: d.locked.clone(), volumes: d.volumes.clone() };
        if let Some(n) = number {
            let part = place.table.find(n).cloned().ok_or_else(|| format!("it has no partition {n}"))?;
            place.folder = folder(d, part.from);
            place.take(Some(part));
        }
        Ok(place)
    }

    /// The partition that is meant, `None`: all of it, also if that is one volume.
    fn meant(&self) -> Option<&Part> {
        self.part.as_ref().filter(|p| p.number > 0)
    }

    /// Whether `now`, found later, is the same disk or image as it was then.
    pub fn is_still(&self, now: &Self) -> bool {
        (self.source.blocks, self.mark, &self.table.parts) == (now.source.blocks, now.mark, &now.table.parts) && self.meant() == now.meant()
    }

    fn take(&mut self, part: Option<Part>) {
        if let Some(p) = &part && p.number > 0 {
            self.name = format!("{}:{}", self.name, p.number);
        }
        self.part = part;
    }

    pub fn is_image(&self) -> bool {
        self.source.is_image()
    }

    /// The file system that is meant: that of the partition, or the only one of the disk. And where it begins.
    pub async fn volume(&self, counts: bool) -> Res<(u64, Volume)> {
        let part = match (&self.part, &self.table.parts[..]) {
            (Some(p), _) | (None, [p]) => p,
            (_, []) => return Err(format!("{}: there is no partition on it", self.name)),
            _ => return Err(format!("{0}: which partition? {0}:{1} is the first one", self.name, self.table.parts[0].number)),
        };
        volume(&self.source, part.from, part.len, counts).await.map(|v| (part.from, v)).map_err(|why| format!("{}: {why}", self.name))
    }
}

/// A partition, or a place where none is.
pub struct Spot {
    /// `1:2`
    pub word: String,
    pub from: u64,
    pub len: u64,
    /// `None`: nothing is there.
    pub part: Option<Part>,
    pub volume: Option<Volume>,
    /// Where its files are.
    pub folder: String,
}

impl Spot {
    pub fn new(disk: &str, part: Part, volume: Volume, folder: String) -> Self {
        let word = if part.number == 0 { disk.into() } else { format!("{disk}:{}", part.number) };
        Self { word, from: part.from, len: part.len, part: Some(part), volume: Some(volume), folder }
    }
}

/// A disk with all that is on it, in the order of their places.
pub struct Seen {
    pub word: String,
    pub name: String,
    pub blocks: u64,
    pub locked: String,
    pub is_image: bool,
    pub table: Res<Table>,
    pub spots: Vec<Spot>,
}

impl Seen {
    async fn of(source: &Source, d: &Platter, word: String) -> Self {
        let table = Table::of(source).await;
        let mut spots = Vec::new();
        if let Ok(t) = &table {
            for p in &t.parts {
                let v = volume(source, p.from, p.len, false).await.unwrap_or_else(|why| Volume { why, ..Volume::default() });
                let folder = if d.number == 0 && t.parts.len() == 1 && !source.is_image() { "/".to_string() } else { folder(d, p.from) };
                spots.push(Spot::new(&word, p.clone(), v, folder));
            }
            if t.sort != Sort::None && t.doubt.is_none() {
                spots.extend(t.gaps().into_iter().map(|(from, len)| Spot { word: word.clone(), from, len, part: None, volume: None, folder: String::new() }));
            }
            spots.sort_by_key(|s| s.from);
        }
        Self { word, name: d.name.clone(), blocks: d.blocks, locked: d.locked.clone(), is_image: source.is_image(), table, spots }
    }

    pub async fn image(ctx: &Ctx, typed: &str) -> Res<Self> {
        let place = Place::find(ctx, typed).await?;
        if !place.is_image() || place.part.is_some() && place.table.sort != Sort::None {
            return Err(format!("{typed}: an image is meant here, all of it"));
        }
        let d = Platter { number: 0, name: "image".into(), blocks: place.source.blocks, volumes: Vec::new(), locked: place.locked.clone() };
        Ok(Self::of(&place.source, &d, place.name).await)
    }

    /// For a list: of an image only its name.
    pub fn title(&self) -> &str {
        if self.is_image { path::name(&self.word) } else { &self.word }
    }
}

pub async fn survey(ctx: &Ctx) -> Vec<Seen> {
    let mut all = Vec::new();
    for d in ctx.now(|w| w.platters()).await {
        all.push(Seen::of(&Source::disk(ctx, &d), &d, word(&d)).await);
    }
    all
}
