//! JPEG as cameras, phones and the web make it: 8 bits, Huffman codes, one scan or many (progressive), restarts, any sampling, also CMYK.
//!
//! A photo of 12 megapixels has more pixels than there is memory. Its blocks of 8x8 are made as 4x4, 2x2 or 1x1 instead, from
//! the lowest cosines only: as good as an average of the pixels, and faster. A progressive one has to be kept as a whole, but
//! then also only these cosines, and one bit for each of the others, as later scans want to know whether they are 0.

use alloc::{vec, vec::Vec};
use core::array::from_fn;
use core::mem::take;
use core::num::Wrapping;

use crate::sink::{Sink, grow};
use crate::{DAMAGED, Fault, be16};

/// Work of a step, in codes and blocks.
const STEP: i32 = 60_000;

/// Where the cosines are that come in zigzag.
const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
/// This cosine isn't kept.
const NOT: u8 = 64;

const FAST: u32 = 9;

struct Codes {
    /// By the next bits: length and symbol; 0: a longer one, or none.
    fast: [u16; 1 << FAST],
    /// Behind the last code of a length, in 16 bits.
    ends: [u32; 17],
    offsets: [i32; 17],
    symbols: [u8; 256],
}

impl Codes {
    fn none() -> Self {
        Self { fast: [0; 1 << FAST], ends: [0; 17], offsets: [0; 17], symbols: [0; 256] }
    }

    fn set(&mut self, counts: &[u8], symbols: &[u8]) -> Result<(), Fault> {
        *self = Self::none();
        self.symbols.get_mut(..symbols.len()).ok_or(DAMAGED)?.copy_from_slice(symbols);
        let (mut code, mut place) = (0u32, 0usize);
        for (len, &count) in (1..=16u32).zip(counts) {
            self.offsets[len as usize] = place as i32 - code as i32;
            for _ in 0..count {
                if len <= FAST && let Some(all) = self.fast.get_mut((code << (FAST - len)) as usize..((code + 1) << (FAST - len)) as usize) {
                    all.fill((len << 8) as u16 | self.symbols[place & 255] as u16);
                }
                code += 1;
                place += 1;
            }
            if code > 1 << len {
                return Err(DAMAGED);
            }
            self.ends[len as usize] = code << (16 - len);
            code <<= 1;
        }
        Ok(())
    }
}

/// The highest first.
#[derive(Default)]
struct Bits {
    at: usize,
    held: u64,
    count: u32,
    /// Zeros that aren't in the file: a marker or the end is there.
    made_up: u32,
    broken: bool,
}

impl Bits {
    /// At least 32 bits.
    #[inline]
    fn fill(&mut self, data: &[u8]) {
        if self.count >= 32 {
            return;
        }
        if let Some(word) = data.get(self.at..).and_then(|d| d.first_chunk().map(|w| u32::from_be_bytes(*w))) {
            // No byte is 0xFF.
            if (!word).wrapping_sub(0x0101_0101) & word & 0x8080_8080 == 0 {
                self.held |= (word as u64) << (32 - self.count);
                self.count += 32;
                self.at += 4;
                return;
            }
        }
        while self.count < 32 {
            let byte = match (data.get(self.at), data.get(self.at + 1)) {
                (Some(0xFF), Some(0)) => {
                    self.at += 2;
                    0xFF
                }
                (Some(0xFF), _) | (None, _) => {
                    self.made_up += 8;
                    0
                }
                (Some(b), _) => {
                    self.at += 1;
                    *b
                }
            };
            self.held |= (byte as u64) << (56 - self.count);
            self.count += 8;
        }
    }

    /// Up to 16.
    #[inline]
    fn take(&mut self, n: u32) -> u32 {
        let bits = (self.held >> 32 >> (32 - n)) as u32;
        self.held <<= n;
        self.count -= n;
        bits
    }

    fn bit(&mut self, data: &[u8]) -> bool {
        self.fill(data);
        self.take(1) == 1
    }

    /// There are 16 more bits then.
    #[inline]
    fn symbol(&mut self, data: &[u8], codes: &Codes) -> u8 {
        self.fill(data);
        let fast = codes.fast[(self.held >> (64 - FAST)) as usize];
        if fast != 0 {
            self.take(fast as u32 >> 8);
            return fast as u8;
        }
        let next = (self.held >> 48) as u32;
        for len in FAST + 1..=16 {
            if next < codes.ends[len as usize] {
                self.take(len);
                return codes.symbols[(codes.offsets[len as usize] + (next >> (16 - len)) as i32) as usize & 255];
            }
        }
        self.broken = true;
        0
    }

    /// A number of `n` bits with its sign.
    #[inline]
    fn number(&mut self, n: u8) -> i32 {
        let n = n as u32 & 15;
        let v = self.take(n) as i32;
        if n > 0 && v < 1 << (n - 1) { v - (1 << n) + 1 } else { v }
    }

    /// Nothing that comes means anything.
    fn over(&self) -> bool {
        self.broken || self.made_up > self.count
    }
}

/// One of the colours.
#[derive(Default)]
struct Part {
    id: u8,
    /// Blocks in a unit.
    h: usize,
    v: usize,
    quant: usize,
    codes: (usize, usize),
    before: i32,
    /// A block is made with so many pixels a side.
    side: usize,
    /// Where each cosine is kept.
    places: Vec<u8>,
    factors: Vec<i32>,
    /// All of its blocks, with those that only fill up the last unit, and those of a scan of its own.
    blocks: (usize, usize),
    own: (usize, usize),
    /// If there is more than one scan.
    kept: Vec<i16>,
    /// Which cosines aren't 0.
    there: Vec<u64>,
    /// The pixels of one row of units.
    pixels: Vec<u8>,
}

impl Part {
    fn width(&self) -> usize {
        self.blocks.0 * self.side
    }

    /// The table may be another one before each scan.
    fn weigh(&mut self, quant: &[[u16; 64]; 4]) {
        self.factors = vec![0; self.side * self.side];
        for (place, q) in self.places.iter().zip(quant[self.quant]) {
            if let Some(to) = self.factors.get_mut(*place as usize) {
                *to = q as i32;
            }
        }
    }
}

#[derive(Default)]
struct Scan {
    parts: Vec<usize>,
    from: usize,
    to: usize,
    high: u32,
    low: u32,
    at: usize,
    count: usize,
    /// Units until a restart.
    left: usize,
    /// So many blocks have nothing in this scan.
    empty: u32,
}

#[derive(Clone, Copy, PartialEq)]
enum At {
    /// Between two scans.
    Markers,
    Scan,
    /// Nothing in it is wanted.
    Skip,
    /// This row of units comes out of what was kept.
    Out(usize),
}

pub struct Jpeg {
    pub size: (usize, usize),
    pub turn: u8,
    pub damaged: bool,
    at: At,
    parts: Vec<Part>,
    quant: [[u16; 64]; 4],
    dc: Vec<Codes>,
    ac: Vec<Codes>,
    restart: usize,
    /// How the colours are mixed, as Adobe says.
    adobe: Option<u8>,
    progressive: bool,
    keep: bool,
    most: (usize, usize),
    units: (usize, usize),
    side: usize,
    scan: Scan,
    bits: Bits,
    /// Colours side by side, and the line.
    wide: [Vec<u8>; 4],
    line: Vec<[u8; 3]>,
}

impl Jpeg {
    pub fn open(data: &[u8]) -> Result<Self, Fault> {
        let none = || (0..4).map(|_| Codes::none()).collect();
        let mut j = Self {
            size: (0, 0), turn: 1, damaged: false, at: At::Markers, parts: Vec::new(), quant: [[1; 64]; 4], dc: none(), ac: none(), restart: 0, adobe: None,
            progressive: false, keep: false, most: (1, 1), units: (0, 0), side: 8, scan: Scan::default(), bits: Bits { at: 2, ..Bits::default() }, wide: Default::default(), line: Vec::new(),
        };
        if !j.markers(data)? {
            return Err(DAMAGED);
        }
        j.keep = j.progressive || j.scan.parts.len() < j.parts.len();
        Ok(j)
    }

    /// Up to the next scan. False: there is none.
    fn markers(&mut self, data: &[u8]) -> Result<bool, Fault> {
        loop {
            // Whatever is between two markers.
            let found = data.get(self.bits.at..).unwrap_or_default().windows(2).position(|w| w[0] == 0xFF && !matches!(w[1], 0 | 0xFF | 0xD0..=0xD8 | 1));
            let Some(skipped) = found else { return Ok(false) };
            let at = self.bits.at + skipped + 2;
            let marker = data[at - 1];
            if marker == 0xD9 {
                return Ok(false);
            }
            let end = at + be16(data, at);
            let Some(part) = data.get(at + 2..end) else { return Ok(false) };
            self.bits.at = end;
            match marker {
                0xC0..=0xC2 => self.frame(part, marker == 0xC2)?,
                0xC4 => self.codes(part)?,
                0xC9..=0xCB | 0xCD..=0xCF => return Err("a JPEG with arithmetic codes, which nearly nothing can read"),
                0xC3 | 0xC5..=0xC7 => return Err("a JPEG of a rare kind (lossless or in layers)"),
                0xDA => {
                    self.begin(part)?;
                    return Ok(true);
                }
                0xDB => self.quants(part)?,
                0xDD => self.restart = be16(part, 0),
                0xE1 if self.parts.is_empty() => self.turn = turn(part).unwrap_or(self.turn),
                0xEE if part.starts_with(b"Adobe") => self.adobe = part.get(11).copied(),
                _ => {}
            }
        }
    }

    fn frame(&mut self, part: &[u8], progressive: bool) -> Result<(), Fault> {
        let &[bits, _, _, _, _, count, ref rest @ ..] = part else { return Err(DAMAGED) };
        if !self.parts.is_empty() {
            return Err(DAMAGED);
        }
        if bits != 8 {
            return Err("a JPEG with more than 8 bits a colour");
        }
        self.size = (be16(part, 3), be16(part, 1));
        self.progressive = progressive;
        if !matches!(count, 1 | 3 | 4) || rest.len() < count as usize * 3 || self.size.0 == 0 || self.size.1 == 0 {
            return Err(DAMAGED);
        }
        for p in rest.as_chunks::<3>().0.iter().take(count as usize) {
            // One alone has nobody to be compared with.
            let (h, v) = if count == 1 { (1, 1) } else { (p[1] as usize >> 4, p[1] as usize & 15) };
            if !(1..=4).contains(&h) || !(1..=4).contains(&v) || p[2] > 3 {
                return Err(DAMAGED);
            }
            self.parts.push(Part { id: p[0], h, v, quant: p[2] as usize, ..Part::default() });
        }
        self.most = self.parts.iter().fold((1, 1), |m, p| (m.0.max(p.h), m.1.max(p.v)));
        let (w, h) = self.size;
        self.units = (w.div_ceil(8 * self.most.0), h.div_ceil(8 * self.most.1));
        for p in &mut self.parts {
            p.blocks = (self.units.0 * p.h, self.units.1 * p.v);
            p.own = ((w * p.h).div_ceil(8 * self.most.0), (h * p.v).div_ceil(8 * self.most.1));
        }
        Ok(())
    }

    fn codes(&mut self, mut part: &[u8]) -> Result<(), Fault> {
        while let Some((head, rest)) = part.split_first_chunk::<17>() {
            let count = head[1..].iter().map(|n| *n as usize).sum();
            let (symbols, after) = rest.split_at_checked(count).ok_or(DAMAGED)?;
            let tables = if head[0] >> 4 == 0 { &mut self.dc } else { &mut self.ac };
            tables.get_mut(head[0] as usize & 15).ok_or(DAMAGED)?.set(&head[1..], symbols)?;
            part = after;
        }
        Ok(())
    }

    fn quants(&mut self, mut part: &[u8]) -> Result<(), Fault> {
        while let Some((&head, rest)) = part.split_first() {
            let wide = (head >> 4 != 0) as usize;
            let (values, after) = rest.split_at_checked(64 << wide).ok_or(DAMAGED)?;
            let table = self.quant.get_mut(head as usize & 15).ok_or(DAMAGED)?;
            for (i, to) in table.iter_mut().enumerate() {
                *to = if wide == 1 { be16(values, i * 2) as u16 } else { values[i] as u16 };
            }
            part = after;
        }
        Ok(())
    }

    fn begin(&mut self, part: &[u8]) -> Result<(), Fault> {
        let count = *part.first().ok_or(DAMAGED)? as usize;
        let (chosen, rest) = part[1..].split_at_checked(count * 2).ok_or(DAMAGED)?;
        let &[from, to, bits, ..] = rest else { return Err(DAMAGED) };
        let mut scan = Scan { from: from as usize, to: to as usize, high: bits as u32 >> 4, low: bits as u32 & 15, ..Scan::default() };
        for c in chosen.as_chunks::<2>().0 {
            let i = self.parts.iter().position(|p| p.id == c[0]).filter(|i| !scan.parts.contains(i)).ok_or(DAMAGED)?;
            self.parts[i].codes = (c[1] as usize >> 4 & 3, c[1] as usize & 3);
            scan.parts.push(i);
        }
        if !self.progressive {
            (scan.from, scan.to, scan.high, scan.low) = (0, 63, 0, 0);
        }
        let right = scan.from <= scan.to && scan.to < 64 && scan.low < 14 && !scan.parts.is_empty();
        if !right || self.progressive && (scan.from > 0 && scan.parts.len() > 1 || scan.from == 0 && scan.to > 0) {
            return Err(DAMAGED);
        }
        scan.count = match scan.parts[..] {
            [one] if self.parts.len() > 1 => self.parts[one].own.0 * self.parts[one].own.1,
            _ => self.units.0 * self.units.1,
        };
        scan.left = if self.restart > 0 { self.restart } else { usize::MAX };
        self.parts.iter_mut().for_each(|p| p.before = 0);
        self.scan = scan;
        self.bits = Bits { at: self.bits.at, ..Bits::default() };
        Ok(())
    }

    /// Bytes that it needs at this size, what a row of units takes beyond a megabyte included.
    pub fn room(&self, shrink: usize) -> usize {
        let side = 8 / shrink;
        let row = self.parts.len() * self.units.0 * self.most.0 * self.most.1 * side * side;
        row.saturating_sub(1 << 20) + if self.keep { self.parts.iter().map(|p| p.blocks.0 * p.blocks.1 * (side * side * 2 + if side > 1 { 8 } else { 0 })).sum() } else { 0 }
    }

    /// Once, before the first step: 1, 2, 4 or 8 pixels become one, in both directions.
    pub fn prepare(&mut self, shrink: usize) {
        self.side = 8 / shrink;
        let (units, most, keep, side) = (self.units, self.most, self.keep, self.side);
        for p in &mut self.parts {
            // A colour with fewer pixels is made larger right here, if that needs no memory.
            let fewer = (most.0 / p.h).min(most.1 / p.v);
            p.side = if keep { side } else { [8, 4, 2, 1].into_iter().find(|s| *s <= side * fewer).unwrap_or(side) };
            p.places = ZIGZAG.iter().map(|&z| if (z as usize & 7) < p.side && (z as usize >> 3) < p.side { (z >> 3) * p.side as u8 + (z & 7) } else { NOT }).collect();
            p.pixels = vec![0; units.0 * p.h * p.side * p.v * p.side];
            if keep {
                p.kept = Vec::with_capacity(p.blocks.0 * p.blocks.1 * side * side);
                p.there = Vec::with_capacity(if side > 1 { p.blocks.0 * p.blocks.1 } else { 0 });
            }
            p.weigh(&self.quant);
        }
        let width = self.size.0.div_ceil(shrink);
        self.wide = from_fn(|_| vec![0; width]);
        self.line = vec![[0; 3]; width];
        self.first();
    }

    /// Clears some of the memory for the cosines. True: all of it is there.
    pub fn grow(&mut self) -> bool {
        let (keep, area) = (self.keep, self.side * self.side);
        self.parts.iter_mut().all(|p| {
            let blocks = p.blocks.0 * p.blocks.1;
            // One piece each time: `all` ends at the first one that isn't complete.
            !keep || p.kept.len() == blocks * area && (area == 1 || p.there.len() == blocks) || {
                if p.kept.len() < blocks * area {
                    grow(&mut p.kept, blocks * area);
                } else {
                    grow(&mut p.there, blocks);
                }
                false
            }
        })
    }

    /// Before a scan.
    fn first(&mut self) {
        for i in &self.scan.parts {
            self.parts[*i].weigh(&self.quant);
        }
        self.at = if self.scan.from > 0 && self.side == 1 { At::Skip } else { At::Scan };
    }

    pub fn step(&mut self, data: &[u8], sink: &mut Sink) -> Result<bool, Fault> {
        match self.at {
            At::Markers => match self.markers(data) {
                Ok(true) => self.first(),
                Ok(false) => self.at = At::Out(0),
                Err(_) => (self.damaged, self.at) = (true, At::Out(0)),
            },
            At::Skip => {
                let rest = data.get(self.bits.at..).unwrap_or_default();
                let some = &rest[..rest.len().min(1 << 18)];
                match some.windows(2).position(|w| w[0] == 0xFF && !matches!(w[1], 0 | 0xFF | 0xD0..=0xD7)) {
                    Some(n) => (self.bits.at, self.at) = (self.bits.at + n, At::Markers),
                    None if some.len() < 2 => self.at = At::Out(0),
                    None => self.bits.at += some.len() - 1,
                }
            }
            At::Scan => {
                if self.units(data, sink) {
                    if !self.keep {
                        return Ok(true);
                    }
                    self.at = At::Markers;
                }
            }
            At::Out(row) => {
                let mut work = STEP;
                let mut row = row;
                while work > 0 && row < self.units.1 {
                    self.unkeep(row);
                    self.out(row, sink);
                    work -= (self.units.0 * self.most.0 * self.most.1 * (4 + 2 * self.side * self.side)) as i32;
                    row += 1;
                }
                self.at = At::Out(row);
                return Ok(row >= self.units.1);
            }
        }
        Ok(false)
    }

    /// A step of a scan. True: that was its end.
    fn units(&mut self, data: &[u8], sink: &mut Sink) -> bool {
        let mut work = STEP;
        while work > 0 {
            if self.scan.at >= self.scan.count {
                return true;
            }
            if self.scan.left == 0 {
                // The next restart, wherever the data before it ended.
                let next = data.get(self.bits.at..).unwrap_or_default().windows(2).position(|w| w[0] == 0xFF && !matches!(w[1], 0 | 0xFF));
                self.damaged |= self.bits.over();
                match next.map(|n| self.bits.at + n).filter(|at| matches!(data[at + 1], 0xD0..=0xD7)) {
                    Some(at) => self.bits = Bits { at: at + 2, ..Bits::default() },
                    None => {
                        self.damaged = true;
                        return true;
                    }
                }
                (self.scan.left, self.scan.empty) = (self.restart.max(1), 0);
                self.parts.iter_mut().for_each(|p| p.before = 0);
            }
            if self.bits.over() && (self.restart == 0 || self.bits.at + 2 >= data.len()) {
                self.damaged = true;
                return true;
            }
            work -= self.unit(data);
            self.scan.at += 1;
            self.scan.left -= 1;
            if !self.keep && self.scan.at.is_multiple_of(self.units.0) {
                self.out(self.scan.at / self.units.0 - 1, sink);
                work -= (self.units.0 * self.most.0 * self.most.1 * self.side * self.side) as i32;
            }
        }
        false
    }

    fn unit(&mut self, data: &[u8]) -> i32 {
        let Self { scan, parts, bits, units, dc, ac, progressive, keep, .. } = self;
        let mut work = 0;
        let alone = scan.parts.len() == 1 && parts.len() > 1;
        for n in 0..scan.parts.len() {
            let p = &mut parts[scan.parts[n]];
            let (h, v) = if alone { (1, 1) } else { (p.h, p.v) };
            for i in 0..h * v {
                let (x, y) = if alone { (scan.at % p.own.0, scan.at / p.own.0) } else { (scan.at % units.0 * h + i % h, scan.at / units.0 * v + i / h) };
                let (dc, ac) = (&dc[p.codes.0], &ac[p.codes.1]);
                let area = p.side * p.side;
                if !*keep {
                    let mut block = [0i16; 64];
                    work += 4 + area as i32 / 4 + sequential(bits, data, dc, ac, p, &mut block);
                    let width = p.width();
                    let from = y % v * p.side * width + x * p.side;
                    cosines(p.side, &block, &p.factors, &mut p.pixels[from..], width);
                    continue;
                }
                let number = y * p.blocks.0 + x;
                if !*progressive {
                    let mut block = [0i16; 64];
                    work += 4 + sequential(bits, data, dc, ac, p, &mut block);
                    p.kept[number * area..][..area].copy_from_slice(&block[..area]);
                    continue;
                }
                let block = &mut p.kept[number * area..][..area];
                work += 2;
                if scan.from == 0 {
                    if scan.high == 0 {
                        let size = bits.symbol(data, dc);
                        p.before = p.before.wrapping_add(bits.number(size));
                        block[0] = p.before.wrapping_shl(scan.low) as i16;
                    } else if bits.bit(data) {
                        block[0] |= 1 << scan.low;
                    }
                    continue;
                }
                let there = &mut p.there[number];
                work += if scan.high == 0 { first(bits, data, ac, scan, &p.places, block, there) } else { refine(bits, data, ac, scan, &p.places, block, there) };
            }
        }
        work
    }

    /// The pixels of a row of units from the cosines that were kept.
    fn unkeep(&mut self, row: usize) {
        for p in &mut self.parts {
            let area = p.side * p.side;
            let width = p.width();
            for y in 0..p.v {
                let blocks = p.kept.chunks_exact(area).skip((row * p.v + y) * p.blocks.0).take(p.blocks.0);
                for (x, block) in blocks.enumerate() {
                    cosines(p.side, block, &p.factors, &mut p.pixels[y * p.side * width + x * p.side..], width);
                }
            }
        }
    }

    /// A row of units is complete.
    fn out(&mut self, row: usize, sink: &mut Sink) {
        let lines = self.most.1 * self.side;
        let (parts, side, most, adobe) = (&self.parts, self.side, self.most, self.adobe);
        let mut wide = take(&mut self.wide);
        for y in 0..lines {
            for (p, wide) in parts.iter().zip(&mut wide) {
                let from = &p.pixels[y * p.v * p.side / lines * p.width()..][..p.width()];
                stretch(from, p.h * p.side, most.0 * side, wide);
            }
            let [a, b, c, d] = &wide;
            let colours = a.iter().zip(b).zip(c);
            match parts.len() {
                1 => self.line.iter_mut().zip(a).for_each(|(to, v)| *to = [*v; 3]),
                3 if adobe == Some(0) || adobe.is_none() && parts.iter().map(|p| p.id).eq(*b"RGB") => self.line.iter_mut().zip(colours).for_each(|(to, ((r, g), b))| *to = [*r, *g, *b]),
                3 => self.line.iter_mut().zip(colours).for_each(|(to, ((y, cb), cr))| *to = rgb(*y, *cb, *cr)),
                _ => self.line.iter_mut().zip(colours.zip(d)).for_each(|(to, (((c, m), y), k))| {
                    let inks = if adobe == Some(2) { rgb(*c, *m, *y).map(|v| 255 - v) } else { [*c, *m, *y] };
                    // Adobe writes how much light there is, not how much ink.
                    let light = |v: u8| if adobe.is_some() { v as u32 } else { 255 - v as u32 };
                    *to = inks.map(|i| (light(i) * light(*k) / 255) as u8);
                }),
            }
            sink.row(row * lines + y, &self.line);
        }
        self.wide = wide;
    }
}

/// `most` pixels for every `few`.
fn stretch(from: &[u8], few: usize, most: usize, to: &mut [u8]) {
    if few == most {
        let n = to.len().min(from.len());
        to[..n].copy_from_slice(&from[..n]);
    } else if few * 2 == most {
        // Between two pixels a mix of both.
        let mut before = from.first().copied().unwrap_or(0) as u32;
        let next = from.iter().skip(1).chain(from.last());
        for ((pair, &p), &next) in to.chunks_mut(2).zip(from).zip(next) {
            let p = p as u32;
            pair[0] = ((3 * p + before + 2) >> 2) as u8;
            if let Some(second) = pair.get_mut(1) {
                *second = ((3 * p + next as u32 + 2) >> 2) as u8;
            }
            before = p;
        }
    } else {
        to.iter_mut().enumerate().for_each(|(x, to)| *to = from.get(x * few / most).copied().unwrap_or(0));
    }
}

#[inline]
fn rgb(y: u8, cb: u8, cr: u8) -> [u8; 3] {
    let (y, cb, cr) = (((y as i32) << 14) + (1 << 13), cb as i32 - 128, cr as i32 - 128);
    let part = |v: i32| (v >> 14).clamp(0, 255) as u8;
    [part(y + 22_970 * cr), part(y - 5_638 * cb - 11_700 * cr), part(y + 29_032 * cb)]
}

/// A block with all it has. How much work it was.
fn sequential(bits: &mut Bits, data: &[u8], dc: &Codes, ac: &Codes, p: &mut Part, block: &mut [i16; 64]) -> i32 {
    if bits.over() {
        block[0] = p.before as i16;
        return 0;
    }
    let size = bits.symbol(data, dc);
    p.before = p.before.wrapping_add(bits.number(size));
    block[0] = p.before as i16;
    let (mut k, mut work) = (1, 1);
    while k < 64 {
        let symbol = bits.symbol(data, ac);
        work += 1;
        let size = symbol & 15;
        if size == 0 {
            if symbol != 0xF0 {
                break;
            }
            k += 16;
            continue;
        }
        k += symbol as usize >> 4;
        let value = bits.number(size);
        if let Some(to) = p.places.get(k).and_then(|at| block.get_mut(*at as usize)) {
            *to = value as i16;
        }
        k += 1;
    }
    work
}

/// The high bits of some cosines.
fn first(bits: &mut Bits, data: &[u8], ac: &Codes, scan: &mut Scan, places: &[u8], block: &mut [i16], there: &mut u64) -> i32 {
    if scan.empty > 0 {
        scan.empty -= 1;
        return 0;
    }
    let (mut k, mut work) = (scan.from, 0);
    while k <= scan.to {
        let symbol = bits.symbol(data, ac);
        work += 1;
        let (run, size) = (symbol as u32 >> 4, symbol & 15);
        if size == 0 {
            if run < 15 {
                scan.empty = (1 << run) - 1 + bits.take(run);
                break;
            }
            k += 16;
            continue;
        }
        k += run as usize;
        let value = bits.number(size);
        if k > 63 {
            break;
        }
        *there |= 1 << k;
        if let Some(to) = block.get_mut(places[k] as usize) {
            *to = (value << scan.low) as i16;
        }
        k += 1;
    }
    work
}

/// One more bit of them.
fn refine(bits: &mut Bits, data: &[u8], ac: &Codes, scan: &mut Scan, places: &[u8], block: &mut [i16], there: &mut u64) -> i32 {
    let one = 1i16 << scan.low;
    let (mut k, mut work) = (scan.from, 0);
    let mut more = |bits: &mut Bits, k: usize, block: &mut [i16]| {
        work += 1;
        if bits.bit(data) && let Some(v) = block.get_mut(places[k] as usize) && *v & one == 0 {
            *v = if *v >= 0 { v.wrapping_add(one) } else { v.wrapping_sub(one) };
        }
    };
    if scan.empty == 0 {
        while k <= scan.to {
            let symbol = bits.symbol(data, ac);
            let (mut run, size) = (symbol as u32 >> 4, symbol & 15);
            let mut new = 0;
            if size > 0 {
                new = if bits.take(1) == 1 { one } else { -one };
            } else if run < 15 {
                scan.empty = (1 << run) + bits.take(run);
                break;
            }
            while k <= scan.to {
                if *there >> k & 1 != 0 {
                    more(bits, k, block);
                } else if run > 0 {
                    run -= 1;
                } else {
                    if new != 0 {
                        *there |= 1 << k;
                        if let Some(to) = block.get_mut(places[k] as usize) {
                            *to = new;
                        }
                    }
                    k += 1;
                    break;
                }
                k += 1;
            }
            if bits.over() {
                break;
            }
        }
    }
    if scan.empty > 0 {
        let mut left = if k > scan.to { 0 } else { *there >> k << k & (u64::MAX >> (63 - scan.to)) };
        while left != 0 {
            more(bits, left.trailing_zeros() as usize, block);
            left &= left - 1;
        }
        scan.empty -= 1;
    }
    work + (k - scan.from) as i32 / 2 + 2
}

/// The pixels of a block with `side` a side, from as many cosines.
fn cosines(side: usize, block: &[i16], factors: &[i32], out: &mut [u8], width: usize) {
    let value = |i: usize| (block[i] as i32 * factors[i]).clamp(-8192, 8191);
    // 13 bits behind the point. Wrong files may leave the range.
    const A: Wrapping<i32> = Wrapping(10_703); // sqrt 2 cos 1/8 pi
    const B: Wrapping<i32> = Wrapping(4_433); // sqrt 2 cos 3/8 pi
    let byte = |v: i32, down: u32| (v.wrapping_add((128 << down) + (1 << (down - 1))) >> down).clamp(0, 255) as u8;
    if block[1..side * side].iter().all(|v| *v == 0) {
        let all = byte(value(0), 3);
        out.chunks_mut(width).take(side).for_each(|line| line[..side].fill(all));
        return;
    }
    match side {
        2 => {
            let [a, b, c, d] = [value(0), value(1), value(2), value(3)];
            (out[0], out[1]) = (byte(a + b + c + d, 3), byte(a - b + c - d, 3));
            (out[width], out[width + 1]) = (byte(a + b - c - d, 3), byte(a - b - c + d, 3));
        }
        4 => {
            let four = |a: i32, b: i32, c: i32, d: i32| {
                let [a, b, c, d] = [a, b, c, d].map(Wrapping);
                let (x, y, z, w) = ((a + c) << 13, (a - c) << 13, b * B - d * A, b * A + d * B);
                [x + w, y + z, y - z, x - w].map(|v| v.0)
            };
            // Columns first.
            let half: [_; 4] = from_fn(|x| four(value(x), value(4 + x), value(8 + x), value(12 + x)).map(|v| v.wrapping_add(1 << 10) >> 11));
            for (y, line) in out.chunks_mut(width).take(4).enumerate() {
                line[..4].copy_from_slice(&four(half[0][y], half[1][y], half[2][y], half[3][y]).map(|v| byte(v, 18)));
            }
        }
        _ => {
            let half: [_; 8] = from_fn(|x| eight(from_fn(|y| value(y * 8 + x))).map(|v| v.wrapping_add(1 << 10) >> 11));
            for (y, line) in out.chunks_mut(width).take(8).enumerate() {
                line[..8].copy_from_slice(&eight(from_fn(|x| half[x][y])).map(|v| byte(v, 18)));
            }
        }
    }
}

/// One dimension of eight, by Loeffler, Ligtenberg and Moschytz, 13 bits behind the point.
#[inline]
fn eight(s: [i32; 8]) -> [i32; 8] {
    let s = s.map(Wrapping);
    let (p2, p3) = (s[2], s[6]);
    let p1 = (p2 + p3) * Wrapping(4_433);
    let (t2, t3) = (p1 - p3 * Wrapping(15_137), p1 + p2 * Wrapping(6_270));
    let (t0, t1) = ((s[0] + s[4]) << 13, (s[0] - s[4]) << 13);
    let [x0, x3, x1, x2] = [t0 + t3, t0 - t3, t1 + t2, t1 - t2];
    let [t0, t1, t2, t3] = [s[7], s[5], s[3], s[1]];
    let (p1, p2, p3, p4) = (t0 + t3, t1 + t2, t0 + t2, t1 + t3);
    let p5 = (p3 + p4) * Wrapping(9_633);
    let (p1, p2, p3, p4) = (-p1 * Wrapping(7_373), -p2 * Wrapping(20_995), p5 - p3 * Wrapping(16_069), p5 - p4 * Wrapping(3_196));
    let t0 = t0 * Wrapping(2_446) + p1 + p3;
    let t1 = t1 * Wrapping(16_819) + p2 + p4;
    let t2 = t2 * Wrapping(25_172) + p2 + p3;
    let t3 = t3 * Wrapping(12_299) + p1 + p4;
    [x0 + t3, x1 + t2, x2 + t1, x3 + t0, x3 - t0, x2 - t1, x1 - t2, x0 - t3].map(|v| v.0)
}

/// How the camera was held, from its Exif part.
fn turn(part: &[u8]) -> Option<u8> {
    let tiff = part.strip_prefix(b"Exif\0\0")?;
    let little = match tiff.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let short = |at: usize| if little { crate::le16(tiff, at) } else { be16(tiff, at) };
    let long = |at: usize| if little { crate::le32(tiff, at) } else { crate::be32(tiff, at) };
    let list = long(4);
    let entry = (0..short(list)).map(|i| list + 2 + i * 12).take_while(|at| *at < tiff.len()).find(|at| short(*at) == 0x112)?;
    u8::try_from(short(entry + 8)).ok().filter(|t| (1..=8).contains(t))
}
