//! What plays: a tracker's song, or the program of a SID file. Both look alike from outside; the tunes of a SID file are its places in the order.

use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};

use badline_core::c64::psid::SidTune;
use luneo_beam_tune::{Player as Tune, Reader, Song, Waves};

use super::lengths::md5;
use super::sid::{self, Sid};

/// A file that was read. A SID file shows itself as a song without notes.
#[derive(Clone)]
pub struct Source {
    pub song: Arc<Song>,
    pub sid: Option<Arc<SidTune>>,
    /// Of a SID file, for the list of lengths.
    pub sum: Option<[u8; 16]>,
}

/// The same while its samples still have to be undone.
pub struct Raw {
    song: Song,
    sid: Option<Arc<SidTune>>,
    sum: Option<[u8; 16]>,
}

impl Raw {
    pub fn read(data: Vec<u8>) -> Result<Self, &'static str> {
        if data.starts_with(b"PSID") || data.starts_with(b"RSID") {
            let (song, tune) = sid::read(&data)?;
            return Ok(Self { song, sid: Some(tune), sum: Some(md5(&data)) });
        }
        Ok(Self { song: Song::read(data)?, sid: None, sum: None })
    }

    pub fn unpack(&mut self, most: usize) -> bool {
        self.song.unpack(most)
    }

    pub fn ready(self) -> Source {
        Source { song: Arc::new(self.song), sid: self.sid, sum: self.sum }
    }
}

impl Source {
    pub fn silence() -> Self {
        Self { song: Arc::new(Song::silence()), sid: None, sum: None }
    }
}

#[derive(Clone)]
pub enum Music {
    Module(Box<Tune>),
    Sid(Box<Sid>),
}

use Music::*;

impl Music {
    pub fn new(source: &Source, rate: u32) -> Self {
        match &source.sid {
            None => Module(Box::new(Tune::new(source.song.clone(), rate))),
            Some(tune) => Sid(Box::new(sid::Sid::new(tune.clone(), rate))),
        }
    }

    pub fn module(&self) -> Option<&Tune> {
        if let Module(m) = self { Some(m) } else { None }
    }

    pub fn module_mut(&mut self) -> Option<&mut Tune> {
        if let Module(m) = self { Some(m) } else { None }
    }

    pub fn sid(&self) -> Option<&Sid> {
        if let Sid(s) = self { Some(s) } else { None }
    }

    pub fn play(&mut self, out: &mut [[f32; 2]], waves: Option<&mut Waves>, to_end: bool) -> usize {
        match self {
            Module(m) => m.play(out, waves, to_end),
            Sid(s) => s.play(out, waves, to_end),
        }
    }

    /// Time passes, and nothing is heard.
    pub fn skip(&mut self, samples: usize, to_end: bool) -> usize {
        match self {
            Module(m) => m.skip(samples, to_end),
            // Its chips are read by its program: they always run.
            Sid(s) => s.play(&mut vec![[0.0; 2]; samples], None, to_end),
        }
    }

    /// No more notes, as another one begins.
    pub fn hold(&mut self) {
        if let Module(m) = self {
            m.held = true;
        }
    }

    pub fn seek(&mut self, order: usize) {
        match self {
            Module(m) => m.seek(order),
            Sid(s) => s.start(order),
        }
    }

    /// Place in the order, and row.
    pub fn now(&self) -> (usize, u16) {
        match self {
            Module(m) => m.now(),
            Sid(s) => (s.song(), 0),
        }
    }

    pub fn time(&self) -> u64 {
        match self {
            Module(m) => m.time(),
            Sid(s) => s.time(),
        }
    }

    pub fn set_rate(&mut self, rate: u32) {
        match self {
            Module(m) => m.set_rate(rate),
            Sid(s) => s.set_rate(rate),
        }
    }

    pub fn muted(&self) -> u32 {
        match self {
            Module(m) => m.muted,
            Sid(s) => s.muted,
        }
    }

    pub fn mute(&mut self, channels: u32) {
        match self {
            Module(m) => m.muted = channels,
            Sid(s) => s.muted = channels,
        }
    }

    /// The sides, of 100.
    pub fn apart(&self) -> u8 {
        match self {
            Module(m) => m.width,
            Sid(s) => s.width,
        }
    }

    pub fn set_apart(&mut self, width: u8) {
        match self {
            Module(m) => m.width = width,
            Sid(s) => s.width = width,
        }
    }

    pub fn save(&self, rate: u32) -> Vec<u8> {
        match self {
            Module(m) => {
                let (mut copy, mut out) = (m.clone(), Vec::new());
                copy.set_rate(rate);
                copy.keep(&mut out);
                out
            }
            Sid(s) => s.save(),
        }
    }

    /// False: it doesn't fit, and this one is of no use any more.
    pub fn load(&mut self, from: &[u8], rate: u32) -> bool {
        match self {
            Module(m) => {
                let mut reader = Reader::new(from);
                m.set_rate(rate);
                m.keep(&mut reader);
                !reader.ended && reader.left.is_empty()
            }
            Sid(s) => s.load(from),
        }
    }
}
