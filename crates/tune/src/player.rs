//! Plays a song, tick by tick.

use alloc::{sync::Arc, vec::Vec};

use crate::channel::Channel;
use crate::flow::Flow;
use crate::keep::{Keep, Kept, keep};
use crate::song::Song;

/// What each channel gave since `begin`, for a picture of it: every second sample.
#[derive(Clone, Default)]
pub struct Waves {
    data: Vec<i8>,
    /// Samples so far, all of them.
    count: usize,
}

impl Waves {
    /// Per channel.
    const MOST: usize = 512;

    pub fn begin(&mut self, channels: usize) {
        self.data.clear();
        self.data.resize(channels * Self::MOST, 0);
        self.count = 0;
    }

    pub fn of(&self, channel: usize) -> &[i8] {
        self.data.get(channel * Self::MOST..).and_then(|d| d.get(..self.count.div_ceil(2).min(Self::MOST))).unwrap_or(&[])
    }
}

#[derive(Clone)]
pub struct Player {
    song: Arc<Song>,
    flow: Flow,
    /// Of the row.
    tick: u32,
    /// The row that is heard: `flow` is ahead by a tick at its end.
    now: (usize, u16),
    channels: Vec<Channel>,
    rate: u32,
    /// Until the next tick, in samples times the tempo.
    wait: u32,
    /// One bit per channel.
    pub muted: u32,
    /// How far apart the sides are, of 100.
    pub width: u8,
}

impl Player {
    /// Of all channels together: what comes out times this is at most 1, if not too many are loud at once.
    pub const LOUDNESS: f32 = 0.21;

    /// From the beginning. The song has to be unpacked.
    pub fn new(song: Arc<Song>, rate: u32) -> Self {
        let channels = song.pans.iter().map(|p| Channel::new(*p)).collect();
        Self { flow: Flow::new(&song), tick: 0, now: (0, 0), channels, rate, wait: 0, muted: 0, width: song.width, song }
    }

    pub fn song(&self) -> &Arc<Song> {
        &self.song
    }

    pub fn set_rate(&mut self, rate: u32) {
        self.wait = (self.wait as u64 * rate as u64 / self.rate as u64) as u32;
        self.rate = rate;
    }

    /// Place in the order, and row.
    pub fn now(&self) -> (usize, u16) {
        self.now
    }

    /// How far it is on its way to the next row, of 1.
    pub fn part(&self) -> f32 {
        let all = (self.flow.speed * (1 + self.flow.delay as u32)).max(1);
        // Behind the last tick `flow` is at the next row already.
        (if self.tick == 0 { all } else { self.tick } - 1) as f32 / all as f32
    }

    /// Microseconds since the start.
    pub fn time(&self) -> u64 {
        self.flow.time
    }

    /// Ticks per row, and beats per minute.
    pub fn speed(&self) -> (u32, u32) {
        (self.flow.speed, self.flow.tempo)
    }

    pub fn set_speed(&mut self, speed: u32) {
        self.flow.speed = speed.clamp(1, 31);
    }

    pub fn set_tempo(&mut self, tempo: u32) {
        self.flow.tempo = tempo.clamp(32, 255);
    }

    /// How often it came around since the start.
    pub fn rounds(&self) -> u32 {
        self.flow.rounds
    }

    /// The instrument that sounds in a channel, from 1; 0: silence.
    pub fn sounds(&self, channel: usize) -> usize {
        self.channels.get(channel).filter(|c| c.playing).map_or(0, |c| c.sounding as usize)
    }

    /// Goes on at this place of the order.
    pub fn seek(&mut self, order: usize) {
        if order >= self.song.orders.len() {
            return;
        }
        let rounds = self.flow.rounds;
        self.flow = Flow::at(&self.song, order);
        (self.flow.rounds, self.tick, self.wait) = (rounds, 0, 0);
        self.now = (order, self.flow.row);
        self.channels.iter_mut().zip(&self.song.pans).for_each(|(c, pan)| c.stop(*pan));
    }

    fn next_tick(&mut self) {
        let (song, flow) = (&*self.song, &mut self.flow);
        let first = self.tick == 0;
        if first {
            self.now = (flow.order, flow.row);
        }
        for (i, channel) in self.channels.iter_mut().enumerate() {
            if first {
                let cell = song.cell(flow.pattern(song), flow.row, i);
                flow.effect(i, cell, song.is_mod);
                channel.begin(cell, song);
            } else {
                channel.go_on(self.tick % flow.speed, flow.speed, song);
                flow.loudness = (flow.loudness as i32 + channel.loudness()).clamp(0, 64) as u8;
            }
        }
        for (i, channel) in self.channels.iter_mut().enumerate() {
            channel.update(song, flow.loudness, self.width, self.muted >> i & 1 != 0, self.rate);
        }
        flow.time += flow.tick();
        self.tick += 1;
        if self.tick >= flow.speed * (1 + flow.delay as u32) {
            self.tick = 0;
            flow.next(song);
        }
    }

    /// Adds the next samples, left and right, to `out`.
    pub fn play(&mut self, mut out: &mut [[f32; 2]], mut waves: Option<&mut Waves>) {
        while !out.is_empty() {
            let count = self.tick_and_count(out.len());
            let (now, later) = out.split_at_mut(count);
            for (i, channel) in self.channels.iter_mut().enumerate() {
                match &mut waves {
                    None => channel.mix(&self.song, now, |_, _| {}),
                    Some(waves) => {
                        let first = waves.count;
                        let to = waves.data.get_mut(i * Waves::MOST..).and_then(|d| d.get_mut(..Waves::MOST)).unwrap_or_default();
                        channel.mix(&self.song, now, |at, [left, right]| {
                            let at = first + at;
                            if at.is_multiple_of(2)
                                && let Some(to) = to.get_mut(at / 2)
                            {
                                *to = ((left + right) * 63.0) as i8;
                            }
                        });
                    }
                }
            }
            if let Some(waves) = &mut waves {
                waves.count += count;
            }
            out = later;
        }
    }

    /// Time passes, but nothing is computed that only could be heard.
    pub fn skip(&mut self, mut samples: usize) {
        while samples > 0 {
            samples -= self.tick_and_count(samples);
        }
    }

    /// The next tick if it is time, and how many samples there are up to the one after it.
    fn tick_and_count(&mut self, most: usize) -> usize {
        // A tick takes 2.5 s / tempo.
        if self.wait < self.flow.tempo {
            self.wait += self.rate * 5 / 2;
            self.next_tick();
        }
        let count = ((self.wait / self.flow.tempo) as usize).clamp(1, most);
        self.wait = self.wait.saturating_sub(count as u32 * self.flow.tempo);
        count
    }

    /// All but the song and the rate. What comes from another song does no harm, but makes no sense.
    pub fn keep(&mut self, to: &mut dyn Keep) {
        keep!(to; self.flow, self.tick, self.now.0, self.now.1, self.wait, self.muted, self.width);
        for channel in &mut self.channels {
            channel.keep(to);
        }
        // Nothing may be divided by zero.
        self.flow.speed = self.flow.speed.max(1);
        self.flow.tempo = self.flow.tempo.max(32);
    }
}
