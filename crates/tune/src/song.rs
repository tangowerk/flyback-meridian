//! What is in a file. It stays in memory as it is: patterns are read from it while they play, samples are only undone in their place.

use alloc::{string::String, vec, vec::Vec};

use crate::flow::Flow;

pub const CHANNELS: usize = 32;
/// Units of the period per semitone, where they are linear.
pub const SEMITONE: i32 = 64;
pub const HIGHEST_PERIOD: i32 = 120 * SEMITONE;
/// In the period's units an Amiga's have four times their number, so that slides are the same everywhere.
pub const AMIGA: i32 = 4;
/// Rows of a song that never comes around, before the look at its length gives up.
const MOST_ROWS: usize = 40_000;
/// Bytes in front of the patterns of a MOD with 15 sounds.
const EARLY: usize = 600;
/// So far apart are the channels of a MOD, of 100. An Amiga has each on one side only, which hurts with headphones.
const MOD_WIDTH: u8 = 50;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Loop {
    #[default]
    None,
    Forward,
    PingPong,
}

#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub name: String,
    /// In the file, in bytes.
    pub start: usize,
    pub bytes: usize,
    /// Two bytes each.
    pub wide: bool,
    /// In samples; of the loop, if there is one.
    pub end: u32,
    pub loop_start: u32,
    pub kind: Loop,
    pub volume: u8,
    /// `None`: the channel's.
    pub pan: Option<u8>,
    pub fine: i8,
    pub relative: i8,
}

/// Of volume or panning: up to 12 points of tick and value.
#[derive(Clone, Debug, Default)]
pub struct Envelope {
    pub points: Vec<(u16, u16)>,
    /// Ticks.
    pub sustain: Option<u16>,
    pub around: Option<(u16, u16)>,
}

impl Envelope {
    fn read(points: &[u8], count: u8, sustain: u8, start: u8, end: u8, kind: u8) -> Option<Self> {
        let points: Vec<_> = points.as_chunks::<4>().0.iter().take(count as usize).map(|p| (u16::from_le_bytes([p[0], p[1]]), u16::from_le_bytes([p[2], p[3]]).min(64))).collect();
        if kind & 1 == 0 || points.is_empty() {
            return None;
        }
        let tick = |i: u8| points.get(i as usize).map(|p| p.0);
        let around = tick(start).zip(tick(end)).filter(|(from, to)| kind & 4 != 0 && from <= to);
        Some(Self { sustain: tick(sustain).filter(|_| kind & 2 != 0), around, points })
    }

    /// 0 to 64.
    pub fn at(&self, tick: u16) -> f32 {
        let next = self.points.iter().position(|p| p.0 > tick);
        match next {
            None => self.points.last().map_or(64.0, |p| p.1 as f32),
            Some(0) => self.points[0].1 as f32,
            Some(i) => {
                let ((x0, y0), (x1, y1)) = (self.points[i - 1], self.points[i]);
                y0 as f32 + (y1 as f32 - y0 as f32) * (tick - x0) as f32 / (x1 - x0) as f32
            }
        }
    }

    /// The tick after this one.
    pub fn after(&self, tick: u16, released: bool) -> u16 {
        if self.sustain == Some(tick) && !released {
            return tick;
        }
        let next = tick.saturating_add(1);
        match self.around {
            Some((from, to)) if next == to && !(released && self.sustain == Some(to)) => from,
            _ => next,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Instrument {
    pub name: String,
    /// Which of `samples` each note has, from the first one of this instrument.
    pub keys: Vec<u8>,
    /// In the list of all samples.
    pub first: u16,
    pub count: u16,
    pub volume: Option<Envelope>,
    pub pan: Option<Envelope>,
    /// Per tick after the key was let go, of 32,768.
    pub fade: u16,
    /// Vibrato of its own: kind, sweep, depth, rate.
    pub vibrato: [u8; 4],
}

/// What is written for one channel in one row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    /// From 1, the C-0; 97: the key is let go.
    pub note: u8,
    pub instrument: u8,
    /// As in an XM: 0x10 to 0x50, or an effect.
    pub volume: u8,
    pub effect: u8,
    pub value: u8,
    /// What a MOD has in place of a note.
    pub period: u16,
}

/// Where a place in the order begins, the first time it is reached.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    /// Microseconds from the start.
    pub time: u64,
    pub row: u16,
    pub speed: u32,
    pub tempo: u32,
    pub loudness: u8,
}

/// Samples that still have to be undone: which one, and how far.
#[derive(Default)]
struct Work {
    sample: usize,
    at: usize,
    value: u16,
}

pub struct Song {
    file: Vec<u8>,
    work: Work,
    pub title: String,
    /// What it was made with, or its kind.
    pub tracker: String,
    pub channels: usize,
    pub orders: Vec<u8>,
    pub restart: usize,
    pub speed: u32,
    pub tempo: u32,
    /// Place of every row in the file, all patterns one after the other.
    rows: Vec<u32>,
    /// First of `rows`, and how many.
    patterns: Vec<(u32, u16)>,
    /// From one row of a MOD's four channels to that of the next four.
    four: usize,
    /// By the rules of ProTracker, otherwise of FastTracker 2.
    pub is_mod: bool,
    /// By those of its first ancestor.
    ultimate: bool,
    /// Periods are linear, or those of the Amiga.
    pub linear: bool,
    /// The lowest and the highest period.
    pub range: (i32, i32),
    pub instruments: Vec<Instrument>,
    pub samples: Vec<Sample>,
    /// Of the channels at the start.
    pub pans: Vec<u8>,
    /// How far apart the sides are, of 100.
    pub width: u8,
    /// By place in the order; `None`: it is never reached.
    pub marks: Vec<Option<Mark>>,
    /// Microseconds until it comes around.
    pub length: u64,
}

fn u16_at(file: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(file.get(at..)?.first_chunk().copied()?) as usize)
}

fn u32_at(file: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(file.get(at..)?.first_chunk().copied()?) as usize)
}

/// Musicians wrote on the PC and on the Amiga, some of them pictures: what isn't ASCII is a space.
fn text(bytes: &[u8]) -> String {
    let text: String = bytes.iter().take_while(|b| **b != 0).map(|b| if (b' '..=b'~').contains(b) { *b as char } else { ' ' }).collect();
    text.trim_end().into()
}

/// The channels of a MOD, by the four letters behind its orders.
fn channels(tag: &[u8]) -> Option<usize> {
    let digit = |b: u8| b.is_ascii_digit().then(|| (b - b'0') as usize);
    let tag = tag.first_chunk::<4>()?;
    let count = match tag {
        b"M.K." | b"M!K!" | b"M&K!" | b"N.T." | b"FLT4" | b"EXO4" => 4,
        b"CD81" | b"OKTA" | b"OCTA" | b"FLT8" | b"EXO8" => 8,
        [n, b'C', b'H', b'N'] => digit(*n)?,
        [n, m, b'C', b'H' | b'N'] => digit(*n)? * 10 + digit(*m)?,
        [b'T', b'D', b'Z', n] => digit(*n)?,
        _ => return None,
    };
    (1..=CHANNELS).contains(&count).then_some(count)
}

/// The MOD of the first Soundtrackers: 15 sounds, four channels, and no letters that say so. All of it has to fit instead: every number in the
/// head, every single note, and the size of the file.
fn is_early(file: &[u8]) -> bool {
    let Some((head, rest)) = file.split_at_checked(EARLY) else { return false };
    let is_text = |s: &[u8]| s.iter().all(|b| *b == 0 || *b >= b' ');
    let (sounds, orders) = (head[20..470].as_chunks::<30>().0, &head[472..]);
    let bytes: usize = sounds.iter().map(|h| u16::from_be_bytes([h[22], h[23]]) as usize * 2).sum();
    let sizes = |h: &[u8; 30]| h[24] == 0 && h[25] <= 64 && h[22] < 0x80 && h[26] < 0x80 && h[28] < 0x80;
    let patterns = orders.iter().max().map_or(0, |n| *n as usize + 1) * 1024;
    let good = is_text(&head[..20]) && (1..=128).contains(&head[470]) && patterns <= 64 * 1024 && sounds.iter().all(|h| is_text(&h[..22]) && sizes(h));
    // A little may be missing or too much.
    if !good || bytes == 0 || rest.len() < patterns || rest.len() + 128 < patterns + bytes || rest.len() > patterns + bytes + 1024 {
        return false;
    }
    let mut notes = 0;
    let cells = rest[..patterns].as_chunks::<4>().0;
    cells.iter().all(|[a, b, _, _]| {
        let period = u16::from_be_bytes([*a, *b]);
        notes += (period > 0) as usize;
        period == 0 || (113..=856).contains(&period)
    }) && notes > 0
}

impl Song {
    /// Reads the file. Before it can be heard, `unpack` has to be through.
    pub fn read(file: Vec<u8>) -> Result<Song, &'static str> {
        let mut early = false;
        let mut song = if file.starts_with(b"Extended Module: ") {
            Self::read_xm(&file).ok_or("this XM file is damaged or of an old version")
        } else if let Some(count) = file.get(1080..).and_then(channels) {
            Self::read_mod(&file, count, 31).ok_or("this MOD file is damaged")
        } else if is_early(&file) {
            early = true;
            Self::read_mod(&file, 4, 15).ok_or("this MOD file is damaged")
        } else {
            Err("neither an XM nor a MOD of a kind that is known")
        }?;
        song.file = file;
        if song.is_mod {
            // Nothing to undo.
            song.work.sample = usize::MAX;
            if early {
                song.find_ultimate(song.file[471]);
            }
            song.limit();
        }
        song.measure();
        Ok(song)
    }

    /// Nothing, for the time without a song.
    pub fn silence() -> Song {
        Self::empty()
    }

    /// Names of instruments that there are none of: for another kind of music, which only shows itself as a song.
    pub fn set_names(&mut self, names: impl IntoIterator<Item = String>) {
        self.instruments = names.into_iter().map(|name| Instrument { name, ..Instrument::default() }).collect();
    }

    fn empty() -> Song {
        Song {
            file: Vec::new(),
            work: Work::default(),
            title: String::new(),
            tracker: String::new(),
            channels: 0,
            orders: vec![0],
            restart: 0,
            speed: 6,
            tempo: 125,
            rows: Vec::new(),
            patterns: Vec::new(),
            four: 16,
            is_mod: false,
            ultimate: false,
            linear: true,
            range: (0, HIGHEST_PERIOD),
            instruments: Vec::new(),
            samples: Vec::new(),
            pans: Vec::new(),
            width: 100,
            marks: Vec::new(),
            length: 0,
        }
    }

    fn read_xm(file: &[u8]) -> Option<Song> {
        if u16_at(file, 58)? != 0x104 {
            return None;
        }
        let word = |i: usize| u16_at(file, 64 + 2 * i);
        let (length, channels) = (word(0)?, word(2)?);
        let (patterns, instruments, flags) = (word(3)?, word(4)?, word(5)?);
        let (speed, tempo) = (word(6)? as u32, word(7)? as u32);
        let sizes = (1..=256).contains(&length) && channels <= CHANNELS && patterns <= 256 && instruments <= 256;
        if !sizes || !(1..=31).contains(&speed) || !(32..=1000).contains(&tempo) {
            return None;
        }
        let mut song = Self::empty();
        (song.title, song.tracker) = (text(&file[17..37]).trim_start().into(), text(&file[38..58]));
        song.orders = file.get(80..80 + length)?.into();
        (song.restart, song.channels, song.speed, song.tempo, song.linear) = (word(1)?, channels, speed, tempo, flags & 1 != 0);
        if !song.linear {
            song.range = (1, 32_000);
        }
        song.pans = vec![128; channels];

        let mut at = 60usize + u32_at(file, 60)?;
        for _ in 0..patterns {
            let data = at.checked_add(u32_at(file, at)?)?;
            let (rows, packed) = (u16_at(file, at + 5)?.min(256), u16_at(file, at + 7)?);
            let first = song.rows.len() as u32;
            at = data.checked_add(packed)?;
            let mut cursor = data;
            for _ in 0..rows {
                // Without any data they are empty: behind the end of the file.
                song.rows.push(if cursor < at { cursor as u32 } else { u32::MAX });
                for _ in 0..channels {
                    let first = file.get(cursor).copied().unwrap_or(0);
                    cursor += if first & 128 != 0 { 1 + (first & 31).count_ones() as usize } else { 5 };
                }
            }
            song.patterns.push((first, rows as u16));
        }
        for _ in 0..instruments {
            let (header, count) = (u32_at(file, at)?, u16_at(file, at + 27)?);
            let first = at.checked_add(header)?;
            let mut instrument = Instrument { name: text(file.get(at + 4..at + 26)?), first: song.samples.len() as u16, ..Instrument::default() };
            if count == 0 {
                song.instruments.push(instrument);
                at = first;
                continue;
            }
            if count > 32 {
                return None;
            }
            let h = file.get(at..)?.first_chunk::<241>()?;
            instrument.count = count as u16;
            instrument.keys = h[33..129].into();
            instrument.volume = Envelope::read(&h[129..177], h[225], h[227], h[228], h[229], h[233]);
            instrument.pan = Envelope::read(&h[177..225], h[226], h[230], h[231], h[232], h[234]);
            instrument.vibrato = [h[235], h[236], h[237], h[238]];
            instrument.fade = u16::from_le_bytes([h[239], h[240]]);
            let header = u32_at(file, at + 29)?;
            let mut data = first.checked_add(header.checked_mul(count)?)?;
            for i in 0..count {
                let h = file.get(first + i * header..)?.first_chunk::<40>()?;
                let [bytes, loop_start, loop_length] = [0, 4, 8].map(|i| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]));
                let wide = h[14] & 16 != 0;
                // The end of some files is missing: what is there is played.
                let (start, there) = (data.min(file.len()), (bytes as usize).min(file.len().saturating_sub(data)));
                let [there, loop_start, loop_length] = [there as u32, loop_start, loop_length].map(|n| n >> wide as u32);
                let mut sample = Sample {
                    name: text(&h[18..40]),
                    start,
                    bytes: (there as usize) << wide as u32,
                    wide,
                    volume: h[12].min(64),
                    fine: h[13] as i8,
                    pan: Some(h[15]),
                    relative: h[16] as i8,
                    ..Sample::default()
                };
                sample.set_loop(there, loop_start, loop_length, h[14] & 3);
                song.samples.push(sample);
                data = data.checked_add(bytes as usize)?;
            }
            song.instruments.push(instrument);
            at = data;
        }
        Some(song)
    }

    fn read_mod(file: &[u8], channels: usize, sounds: usize) -> Option<Song> {
        // Behind the sounds: how many orders, where it goes on, the orders, and the four letters.
        let middle = 20 + sounds * 30;
        let early = sounds == 15;
        let patterns = if early { EARLY } else { 1084 };
        // Startrekker's: a pattern of eight is two of four, one behind the other. Read as such, they are put together here.
        let double = !early && channels == 8 && matches!(&file[1080..1084], b"FLT8" | b"EXO8");
        let orders = &file[middle + 2..][..128];
        let count = orders.iter().max().map_or(0, |n| *n as usize + 1);
        let count = if double { count.next_multiple_of(2) } else { count };
        let row = if double { 16 } else { channels * 4 };
        let mut song = Self::empty();
        song.title = text(&file[..20]).trim_start().into();
        song.tracker = if early { "Soundtracker, 15 sounds".into() } else { alloc::format!("{} channels, {}", channels, text(&file[1080..1084])) };
        let length = (file[middle] as usize).clamp(1, 128);
        song.orders = orders[..length].iter().map(|n| if double { n / 2 } else { *n }).collect();
        song.restart = if !early && (file[middle + 1] as usize) < length { file[middle + 1] as usize } else { 0 };
        (song.channels, song.is_mod, song.linear, song.width) = (channels, true, false, MOD_WIDTH);
        // Left, right, right, left.
        song.pans = (0..channels).map(|i| if matches!(i % 4, 0 | 3) { 0 } else { 255 }).collect();
        for i in 0..if double { count / 2 } else { count } {
            song.patterns.push((song.rows.len() as u32, 64));
            let first = patterns + if double { i * 2048 } else { i * 64 * row };
            song.rows.extend((0..64).map(|r| (first + r * row) as u32));
        }
        let mut data = patterns + count * 64 * row;
        if data > file.len() + row * 64 {
            return None;
        }
        if double {
            // One pattern further.
            song.four = 1024;
        }
        for h in file[20..middle].as_chunks::<30>().0 {
            let word = |i: usize| u16::from_be_bytes([h[i], h[i + 1]]) as u32 * 2;
            let bytes = word(22);
            let there = bytes.min(file.len().saturating_sub(data) as u32);
            let fine = ((h[24] << 4) as i8) >> 4;
            let mut sample = Sample { name: text(&h[..22]), start: data.min(file.len()), bytes: there as usize, volume: h[25].min(64), fine: fine * 16, ..Sample::default() };
            // Two bytes are none.
            let around = word(28);
            sample.set_loop(there, if early { word(26) / 2 } else { word(26) }, around, (around > 2) as u8);
            if early && sample.kind != Loop::None {
                // The first ones counted its start in bytes, and what is in front of a loop was never heard.
                let start = core::mem::take(&mut sample.loop_start);
                (sample.start, sample.bytes, sample.end) = (sample.start + start as usize, sample.bytes - start as usize, sample.end - start);
            }
            let first = song.samples.len() as u16;
            song.instruments.push(Instrument { name: sample.name.clone(), keys: vec![0; 96], first, count: 1, ..Instrument::default() });
            song.samples.push(sample);
            data += bytes as usize;
        }
        Some(song)
    }

    /// They had their own clock. The very first one, Ultimate Soundtracker, had only two effects, by other numbers.
    fn find_ultimate(&mut self, clock: u8) {
        let mut seen = 0u16;
        for row in 0..self.rows.len() {
            for cell in (0..self.channels).map(|c| self.cell_at(row, c)) {
                seen |= ((cell.value > 0) as u16) << cell.effect;
            }
        }
        self.ultimate = seen & 2 != 0 && seen & !0b110 == 0;
        // 120 is the 50 Hz of the picture.
        if (1..220).contains(&clock) && clock != 120 {
            let ticks = (240 - clock as u32) * 122;
            self.tempo = ((709_379 * 5 / 2 + ticks / 2) / ticks).clamp(32, 255);
        }
    }

    /// Who stays within an Amiga's notes means its limits, too.
    fn limit(&mut self) {
        let (mut low, mut high) = (u16::MAX, 0);
        for row in 0..self.rows.len() {
            for channel in 0..self.channels {
                let period = self.cell_at(row, channel).period;
                if period > 0 {
                    (low, high) = (low.min(period), high.max(period));
                }
            }
        }
        let limits = self.channels == 4 && low >= 113 && high <= 856;
        self.range = if limits { (113 * AMIGA, 856 * AMIGA) } else { (14 * AMIGA, 6848 * AMIGA) };
    }

    /// Goes through it once, without a sound.
    fn measure(&mut self) {
        self.marks = vec![None; self.orders.len()];
        let mut flow = Flow::new(self);
        for _ in 0..MOST_ROWS {
            if let Some(mark) = self.marks.get_mut(flow.order)
                && mark.is_none()
            {
                *mark = Some(Mark { time: flow.time, row: flow.row, speed: flow.speed, tempo: flow.tempo, loudness: flow.loudness });
            }
            self.cells(flow.pattern(self), flow.row, |channel, cell| flow.effect(channel, cell, self.is_mod));
            flow.pass(self);
            if flow.rounds > 0 {
                break;
            }
        }
        self.length = flow.time;
    }

    /// Undoes the next samples, `most` bytes at once. True: it is ready to be played.
    pub fn unpack(&mut self, mut most: usize) -> bool {
        let Work { sample, at, value } = &mut self.work;
        while let Some(s) = self.samples.get(*sample) {
            if most == 0 {
                return false;
            }
            // Each is the difference to the one before.
            let part = &mut self.file[s.start..][*at..s.bytes.min(at.saturating_add(most & !1))];
            if s.wide {
                for two in part.as_chunks_mut::<2>().0 {
                    *value = value.wrapping_add(u16::from_le_bytes(*two));
                    *two = value.to_le_bytes();
                }
            } else {
                let mut now = *value as u8;
                for byte in part.iter_mut() {
                    now = now.wrapping_add(*byte);
                    *byte = now;
                }
                *value = now as u16;
            }
            *at += part.len();
            most -= part.len().clamp(1, most);
            if *at >= s.bytes {
                (*sample, *at, *value) = (*sample + 1, 0, 0);
            }
        }
        true
    }

    pub fn pattern_rows(&self, pattern: usize) -> u16 {
        self.patterns.get(pattern).map_or(64, |p| p.1)
    }

    /// Empty where there is nothing.
    pub fn cell(&self, pattern: usize, row: u16, channel: usize) -> Cell {
        match self.patterns.get(pattern) {
            Some((first, rows)) if row < *rows && channel < self.channels => self.cell_at(*first as usize + row as usize, channel),
            _ => Cell::default(),
        }
    }

    /// All of a row: in an XM each is behind the one before.
    fn cells(&self, pattern: usize, row: u16, mut to: impl FnMut(usize, Cell)) {
        let Some((first, _)) = self.patterns.get(pattern).filter(|p| row < p.1) else { return };
        let row = *first as usize + row as usize;
        let mut at = self.place(row);
        (0..self.channels).for_each(|channel| to(channel, if self.is_mod { self.cell_at(row, channel) } else { self.next_cell(&mut at) }));
    }

    fn get(&self, at: usize) -> u8 {
        self.file.get(at).copied().unwrap_or(0)
    }

    fn place(&self, row: usize) -> usize {
        self.rows.get(row).map_or(usize::MAX, |r| *r as usize)
    }

    fn cell_at(&self, row: usize, channel: usize) -> Cell {
        let mut at = self.place(row);
        if self.is_mod {
            at = at.saturating_add(channel % 4 * 4 + channel / 4 * self.four);
            let [a, b, c, d] = [0, 1, 2, 3].map(|i| self.get(at.saturating_add(i)));
            let period = u16::from_be_bytes([a & 15, b]);
            let (effect, value) = match (c & 15, d) {
                (1, _) if self.ultimate => (0, d),
                // Down by the first digit, or up by the second one.
                (2, 1..16) if self.ultimate => (1, d),
                (2, _) if self.ultimate => (2, d >> 4),
                usual => usual,
            };
            return Cell { note: note_of(period), instrument: a & 0xF0 | c >> 4, volume: 0, effect, value, period };
        }
        for _ in 0..channel {
            let first = self.get(at);
            at = at.saturating_add(if first & 128 != 0 { 1 + (first & 31).count_ones() as usize } else { 5 });
        }
        self.next_cell(&mut at)
    }

    fn next_cell(&self, at: &mut usize) -> Cell {
        if *at >= self.file.len() {
            return Cell::default();
        }
        let mut next = || {
            *at += 1;
            self.get(*at - 1)
        };
        let first = next();
        let (here, note) = if first & 128 != 0 { (first, None) } else { (0b1_1111, Some(first)) };
        let mut field = |i: u8| if here >> i & 1 == 1 { next() } else { 0 };
        Cell { note: note.unwrap_or_else(|| field(0)), instrument: field(1), volume: field(2), effect: field(3), value: field(4), period: 0 }
    }

    /// The sample of an instrument for a note, both as in a cell.
    pub fn sample_for(&self, instrument: u8, note: u8) -> Option<usize> {
        let instrument = self.instruments.get(instrument.checked_sub(1)? as usize)?;
        let key = *instrument.keys.get(note.checked_sub(1)? as usize)? as u16;
        (key < instrument.count).then_some((instrument.first + key) as usize)
    }

    /// The bytes of a sample.
    pub fn data(&self, sample: &Sample) -> &[u8] {
        self.file.get(sample.start..sample.start + sample.bytes).unwrap_or(&[])
    }

    /// The name of an instrument, from 1, or of its first sample that has one.
    pub fn name(&self, instrument: usize) -> &str {
        let Some(i) = instrument.checked_sub(1).and_then(|i| self.instruments.get(i)) else { return "" };
        let mut samples = self.samples.iter().skip(i.first as usize).take(i.count as usize).map(|s| &s.name);
        if i.name.is_empty() { samples.find(|n| !n.is_empty()).map_or("", |n| n) } else { &i.name }
    }

    /// Bytes in memory.
    pub fn size(&self) -> usize {
        self.file.len()
    }
}

impl Sample {
    /// All in samples.
    fn set_loop(&mut self, there: u32, start: u32, length: u32, kind: u8) {
        let end = start.saturating_add(length).min(there);
        self.kind = match kind {
            _ if start >= end => Loop::None,
            0 => Loop::None,
            1 => Loop::Forward,
            _ => Loop::PingPong,
        };
        (self.loop_start, self.end) = (start, if self.kind == Loop::None { there } else { end });
    }
}

/// The nearest note of an Amiga's period, as in an XM: 428 is the C-4.
fn note_of(period: u16) -> u8 {
    const OCTAVE: [u16; 12] = [1712, 1616, 1525, 1440, 1357, 1281, 1209, 1141, 1077, 1017, 961, 907];
    if period == 0 {
        return 0;
    }
    let (mut period, mut octave) = (period as u32, 2);
    while period < 881 && octave < 8 {
        (period, octave) = (period * 2, octave + 1);
    }
    while period > 1762 && octave > 0 {
        (period, octave) = (period.div_ceil(2), octave - 1);
    }
    let note = (0..12).min_by_key(|i| (OCTAVE[*i] as u32).abs_diff(period)).unwrap_or(0);
    (octave * 12 + note + 1).min(96) as u8
}
