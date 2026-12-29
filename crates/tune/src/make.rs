//! Writes songs as files, for tests: none of anybody else's is in this project.

use alloc::{vec, vec::Vec};

use crate::song::{Cell, Loop};

/// An instrument with one sample.
#[derive(Clone)]
pub struct Voice {
    pub name: &'static str,
    pub wave: Vec<i16>,
    /// 16 bits, in an XM.
    pub wide: bool,
    pub around: Loop,
    /// Where the loop begins; it goes up to the end.
    pub from: usize,
    pub volume: u8,
    pub pan: u8,
    pub fine: i8,
    pub relative: i8,
    /// Points of tick and value, and the point where a held key stays.
    pub envelope: Vec<(u16, u16)>,
    pub sustain: Option<u8>,
    pub fade: u16,
    pub vibrato: [u8; 4],
}

impl Voice {
    pub fn new(name: &'static str, wave: Vec<i16>, around: Loop) -> Self {
        Self { name, wave, wide: false, around, from: 0, volume: 64, pan: 128, fine: 0, relative: 0, envelope: vec![], sustain: None, fade: 0, vibrato: [0; 4] }
    }
}

pub struct Sheet {
    pub title: &'static str,
    pub channels: usize,
    pub linear: bool,
    pub speed: u8,
    pub tempo: u8,
    pub orders: Vec<u8>,
    /// Row by row, each with a cell for every channel.
    pub patterns: Vec<Vec<Cell>>,
    pub voices: Vec<Voice>,
}

/// Note, instrument, volume, effect and value.
pub fn cell(note: u8, instrument: u8, volume: u8, effect: u8, value: u8) -> Cell {
    Cell { note, instrument, volume, effect, value, period: 0 }
}

fn put(file: &mut Vec<u8>, text: &str, len: usize) {
    file.extend(text.bytes().chain(core::iter::repeat(0)).take(len));
}

impl Sheet {
    pub fn xm(&self) -> Vec<u8> {
        let mut f = b"Extended Module: ".to_vec();
        put(&mut f, self.title, 20);
        f.push(0x1a);
        put(&mut f, "luneo-beam", 20);
        f.extend([4, 1]);
        f.extend(276u32.to_le_bytes());
        for word in [self.orders.len(), 0, self.channels, self.patterns.len(), self.voices.len(), self.linear as usize, self.speed as usize, self.tempo as usize] {
            f.extend((word as u16).to_le_bytes());
        }
        f.extend(&self.orders);
        f.resize(336, 0);
        for pattern in &self.patterns {
            let mut packed = Vec::new();
            for c in pattern {
                let fields = [c.note, c.instrument, c.volume, c.effect, c.value];
                packed.push(fields.iter().enumerate().fold(128, |bits, (i, v)| bits | ((*v > 0) as u8) << i));
                packed.extend(fields.iter().filter(|v| **v > 0));
            }
            f.extend(9u32.to_le_bytes());
            f.push(0);
            f.extend(((pattern.len() / self.channels) as u16).to_le_bytes());
            f.extend((packed.len() as u16).to_le_bytes());
            f.extend(packed);
        }
        for v in &self.voices {
            let start = f.len();
            f.extend(263u32.to_le_bytes());
            put(&mut f, v.name, 22);
            f.extend([0, 1, 0]);
            f.extend(40u32.to_le_bytes());
            f.resize(start + 129, 0);
            f.extend(v.envelope.iter().flat_map(|(x, y)| [x.to_le_bytes(), y.to_le_bytes()]).flatten());
            f.resize(start + 225, 0);
            let kind = !v.envelope.is_empty() as u8 | (v.sustain.is_some() as u8) << 1;
            f.extend([v.envelope.len() as u8, 0, v.sustain.unwrap_or(0), 0, 0, 0, 0, 0, kind, 0]);
            f.extend(v.vibrato);
            f.extend(v.fade.to_le_bytes());
            f.resize(start + 263, 0);
            let bytes = |n: usize| ((n << v.wide as u32) as u32).to_le_bytes();
            f.extend(bytes(v.wave.len()));
            f.extend(bytes(v.from));
            f.extend(bytes(v.wave.len() - v.from));
            let kind = v.around as u8 | (v.wide as u8) << 4;
            f.extend([v.volume, v.fine as u8, kind, v.pan, v.relative as u8, 0]);
            put(&mut f, v.name, 22);
            let mut before = 0i16;
            for s in &v.wave {
                if v.wide {
                    f.extend(s.wrapping_sub(before).to_le_bytes());
                    before = *s;
                } else {
                    f.push(((s >> 8) as i8).wrapping_sub(before as i8) as u8);
                    before = s >> 8;
                }
            }
        }
        f
    }

    /// Patterns have 64 rows then. Volumes, envelopes and all else that a MOD doesn't know are left out.
    pub fn module(&self) -> Vec<u8> {
        let mut f = Vec::new();
        put(&mut f, self.title, 20);
        for i in 0..31 {
            let Some(v) = self.voices.get(i) else {
                f.extend([0; 28]);
                f.extend([0, 1]);
                continue;
            };
            put(&mut f, v.name, 22);
            let (len, from) = (v.wave.len() as u16 / 2, v.from as u16 / 2);
            let around = if v.around == Loop::None { 1 } else { len - from };
            f.extend(len.to_be_bytes());
            f.extend([(v.fine / 16) as u8 & 15, v.volume]);
            f.extend(from.to_be_bytes());
            f.extend(around.to_be_bytes());
        }
        f.extend([self.orders.len() as u8, 127]);
        f.extend(&self.orders);
        f.resize(1080, 0);
        f.extend(match self.channels {
            4 => *b"M.K.",
            n @ 1..=9 => [b'0' + n as u8, b'C', b'H', b'N'],
            n => [b'0' + n as u8 / 10, b'0' + n as u8 % 10, b'C', b'H'],
        });
        for pattern in &self.patterns {
            for c in pattern {
                const OCTAVE: [u16; 12] = [1712, 1616, 1525, 1440, 1357, 1281, 1209, 1141, 1077, 1017, 961, 907];
                // The C-2 is the first with this octave.
                let period = if (25..97).contains(&c.note) { OCTAVE[(c.note as usize - 1) % 12] >> ((c.note - 25) / 12) } else { c.period };
                f.extend([c.instrument & 0xF0 | (period >> 8) as u8, period as u8, c.instrument << 4 | c.effect & 15, c.value]);
            }
            f.resize(f.len() + (64 * self.channels).saturating_sub(pattern.len()) * 4, 0);
        }
        self.voices.iter().for_each(|v| f.extend(v.wave.iter().map(|s| (s >> 8) as u8)));
        f
    }

    /// As the first Soundtrackers wrote it: 15 sounds, and the starts of the loops in bytes. For four channels.
    pub fn early(&self) -> Vec<u8> {
        let mut f = self.module();
        f.drain(1080..1084);
        for i in 0..self.voices.len().min(15) {
            let at = 20 + 30 * i + 26;
            let start = u16::from_be_bytes([f[at], f[at + 1]]) * 2;
            f[at..at + 2].copy_from_slice(&start.to_be_bytes());
        }
        f[951] = 120;
        f.drain(20 + 15 * 30..20 + 31 * 30);
        f
    }
}
