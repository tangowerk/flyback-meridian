//! Writes IPF files for tests: what is said here stands in them, also what makes no sense. (The unit tests of crates/a500 use this file, too.)

use alloc::vec::Vec;

#[derive(Clone)]
pub enum Part {
    /// Cells as they are.
    Sync(Vec<u8>),
    Raw(Vec<u8>),
    /// In MFM.
    Data(Vec<u8>),
    Gap(Vec<u8>),
    /// So many bytes that are read otherwise each time.
    Weak(usize),
    /// This many bits of it, if the file counts bits.
    Bits(Vec<u8>, usize),
}

/// What fills a gap: a sample, how many bits of it, and how many are written altogether.
pub type Filling = (Vec<u8>, usize, Option<usize>);

#[derive(Clone, Default)]
pub struct Block {
    pub parts: Vec<Part>,
    /// In cells.
    pub gap: usize,
    pub value: u8,
    pub after: Vec<Filling>,
    pub before: Vec<Filling>,
    pub in_bits: bool,
}

#[derive(Clone, Default)]
pub struct Track {
    pub track: usize,
    pub density: u32,
    pub start: usize,
    pub blocks: Vec<Block>,
}

pub const CAPS: u32 = 1;
pub const SPS: u32 = 2;
pub const AMIGA: u32 = 1;

pub fn crc(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |c: u32, b| (0..8).fold(c ^ *b as u32, |c, _| c >> 1 ^ if c & 1 != 0 { 0xEDB8_8320 } else { 0 }))
}

/// A record with its sum.
pub fn record(kind: &[u8; 4], fields: &[u32]) -> Vec<u8> {
    let mut out = kind.to_vec();
    [12 + 4 * fields.len() as u32, 0].iter().chain(fields).for_each(|n| out.extend(n.to_be_bytes()));
    let sum = crc(&out);
    out[8..12].copy_from_slice(&sum.to_be_bytes());
    out
}

fn head(out: &mut Vec<u8>, kind: u8, size: usize) {
    let size = (size as u32).to_be_bytes();
    let from = size.iter().position(|b| *b != 0).unwrap_or(3);
    out.push((4 - from as u8) << 5 | kind);
    out.extend(&size[from..]);
}

impl Part {
    fn cells(&self) -> usize {
        match self {
            Part::Sync(d) | Part::Raw(d) => 8 * d.len(),
            Part::Data(d) | Part::Gap(d) => 16 * d.len(),
            Part::Weak(n) => 16 * n,
            Part::Bits(_, n) => 2 * n,
        }
    }

    fn write(&self, in_bits: bool, out: &mut Vec<u8>) {
        let unit = if in_bits { 8 } else { 1 };
        let (kind, data, size) = match self {
            Part::Sync(d) => (1, &d[..], unit * d.len()),
            Part::Data(d) => (2, &d[..], unit * d.len()),
            Part::Gap(d) => (3, &d[..], unit * d.len()),
            Part::Raw(d) => (4, &d[..], unit * d.len()),
            Part::Weak(n) => (5, &[][..], unit * n),
            Part::Bits(d, n) => (2, &d[..], *n),
        };
        head(out, kind, size);
        out.extend(data);
    }
}

/// The descriptors and streams of a track.
fn content(encoder: u32, blocks: &[Block]) -> Vec<u8> {
    let (mut heads, mut out) = (Vec::new(), Vec::new());
    let area = 32 * blocks.len();
    for b in blocks {
        let gap_at = area + out.len();
        for list in [&b.after, &b.before].into_iter().filter(|l| !l.is_empty()) {
            for (sample, bits, most) in list {
                if let Some(most) = most {
                    head(&mut out, 1, *most);
                }
                head(&mut out, 2, *bits);
                out.extend(sample);
            }
            out.push(0);
        }
        let at = area + out.len();
        b.parts.iter().for_each(|p| p.write(b.in_bits, &mut out));
        out.push(0);
        let cells = b.parts.iter().map(Part::cells).sum::<usize>();
        let flags = !b.after.is_empty() as usize | (!b.before.is_empty() as usize) << 1 | (b.in_bits as usize) << 2;
        // The older encoder says how many bytes these are instead.
        let (middle, flags) = if encoder == SPS { ([gap_at, 1], flags) } else { ([cells.div_ceil(8), b.gap.div_ceil(8)], 0) };
        for n in [cells, b.gap, middle[0], middle[1], 1, flags, b.value as usize, at] {
            heads.extend((n as u32).to_be_bytes());
        }
    }
    [heads, out].concat()
}

pub fn write(encoder: u32, platform: u32, tracks: &[Track]) -> Vec<u8> {
    let mut out = record(b"CAPS", &[]);
    let last = tracks.iter().map(|t| t.track / 2).max().unwrap_or(0) as u32;
    out.extend(record(b"INFO", &[1, encoder, 1, 1, 1, 0, 0, last, 0, 1, 20_000_101, 0, platform, 0, 0, 0, 0, 0, 0, 0, 0]));
    let (mut heads, mut contents) = (Vec::new(), Vec::new());
    for (i, t) in tracks.iter().enumerate() {
        let sizes = |f: fn(&Block) -> usize| t.blocks.iter().map(f).sum::<usize>() as u32;
        let (data, gap) = (sizes(|b| b.parts.iter().map(Part::cells).sum()), sizes(|b| b.gap));
        let weak = t.blocks.iter().flat_map(|b| &b.parts).any(|p| matches!(p, Part::Weak(_)));
        let key = i as u32 + 1;
        heads.extend(record(b"IMGE", &[
            t.track as u32 / 2, t.track as u32 % 2, t.density, 1, (data + gap).div_ceil(8), t.start as u32 / 8, t.start as u32, data, gap, data + gap,
            t.blocks.len() as u32, 0, weak as u32, key, 0, 0, 0,
        ]));
        let content = if t.blocks.is_empty() { Vec::new() } else { content(encoder, &t.blocks) };
        contents.extend(record(b"DATA", &[content.len() as u32, 8 * content.len() as u32, crc(&content), key]));
        contents.extend(content);
    }
    out.extend(heads);
    out.extend(contents);
    out
}

/// The sums of all records as they have to be, after something was changed in them.
pub fn mend(file: &mut [u8]) {
    let long = |file: &[u8], at: usize| file.get(at..at + 4).map_or(0, |b| u32::from_be_bytes(b.try_into().unwrap()) as usize);
    let mut at = 0;
    while at + 12 <= file.len() {
        let end = at.saturating_add(long(file, at + 4));
        if end < at + 12 || end > file.len() {
            return;
        }
        let mut next = end;
        if &file[at..at + 4] == b"DATA" && end >= at + 28 {
            next = end.saturating_add(long(file, at + 12));
            if next > file.len() {
                return;
            }
            let sum = crc(&file[end..next]);
            file[at + 20..at + 24].copy_from_slice(&sum.to_be_bytes());
        }
        file[at + 8..at + 12].fill(0);
        let sum = crc(&file[at..end]);
        file[at + 8..at + 12].copy_from_slice(&sum.to_be_bytes());
        at = next;
    }
}
