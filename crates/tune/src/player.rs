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

    /// The next samples of all channels, as many of each.
    pub fn put(&mut self, channels: impl Iterator<Item = impl ExactSizeIterator<Item = i8>>) {
        let mut count = 0;
        for (to, from) in self.data.as_chunks_mut::<{ Self::MOST }>().0.iter_mut().zip(channels) {
            count = from.len();
            let first = self.count.div_ceil(2);
            let to = to.get_mut(first..).unwrap_or_default();
            to.iter_mut().zip(from.skip(self.count % 2).step_by(2)).for_each(|(to, from)| *to = from);
        }
        self.count += count;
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
    rounds: u32,
    channels: Vec<Channel>,
    rate: u32,
    /// Until the next tick, in samples times the tempo.
    wait: u32,
    /// No more rows: what sounds goes on.
    pub held: bool,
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
        Self { flow: Flow::new(&song), tick: 0, now: (0, 0), rounds: 0, channels, rate, wait: 0, held: false, muted: 0, width: song.width, song }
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
        self.rounds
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
            (self.now, self.rounds) = ((flow.order, flow.row), flow.rounds);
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

    /// Whether the next sample is the first of another round.
    fn at_end(&self) -> bool {
        self.wait < self.flow.tempo && self.tick == 0 && self.flow.rounds != self.rounds
    }

    /// Adds the next samples, left and right, to `out`. With `to_end` it stops where the song would come around. Returns how many.
    pub fn play(&mut self, mut out: &mut [[f32; 2]], mut waves: Option<&mut Waves>, to_end: bool) -> usize {
        let all = out.len();
        while !out.is_empty() && !(to_end && self.at_end()) {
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
        all - out.len()
    }

    /// The same, but nothing is computed that only could be heard.
    pub fn skip(&mut self, samples: usize, to_end: bool) -> usize {
        let mut left = samples;
        while left > 0 && !(to_end && self.at_end()) {
            left -= self.tick_and_count(left);
        }
        samples - left
    }

    /// The next tick if it is time, and how many samples there are up to the one after it.
    fn tick_and_count(&mut self, most: usize) -> usize {
        // A tick takes 2.5 s / tempo.
        if self.wait < self.flow.tempo {
            self.wait += self.rate * 5 / 2;
            if !self.held {
                self.next_tick();
            }
        }
        let count = ((self.wait / self.flow.tempo) as usize).clamp(1, most);
        self.wait = self.wait.saturating_sub(count as u32 * self.flow.tempo);
        count
    }

    /// All but the song and the rate. What comes from another song does no harm, but makes no sense.
    pub fn keep(&mut self, to: &mut dyn Keep) {
        keep!(to; self.flow, self.tick, self.now.0, self.now.1, self.rounds, self.wait, self.held, self.muted, self.width);
        for channel in &mut self.channels {
            channel.keep(to);
        }
        // Nothing may be divided by zero, or overflow.
        self.flow.speed = self.flow.speed.clamp(1, 255);
        self.flow.tempo = self.flow.tempo.clamp(32, 1000);
        self.flow.time = self.flow.time.min(1 << 60);
        self.flow.row = self.flow.row.min(255);
        self.flow.order = self.flow.order.min(255);
        self.tick = self.tick.min(1 << 16);
        self.wait = self.wait.min(1 << 24);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keep::Reader;
    use crate::make::{Sheet, Voice, cell};
    use crate::song::{Cell, Loop};

    const RATE: usize = 48_000;
    /// At speed 6 and 125 beats per minute.
    const ROW: usize = 5760;
    const NONE: Cell = Cell { note: 0, instrument: 0, volume: 0, effect: 0, value: 0, period: 0 };

    /// One channel, one instrument: a square of 32 samples in a loop.
    fn sheet(patterns: &[&[Cell]]) -> Sheet {
        let square = (0..32).map(|i| if i < 16 { 64 << 8 } else { -64 << 8 }).collect();
        let patterns: Vec<Vec<Cell>> = patterns.iter().map(|p| p.to_vec()).collect();
        let orders = (0..patterns.len() as u8).collect();
        Sheet { title: "test", channels: 1, linear: true, speed: 6, tempo: 125, orders, patterns, voices: vec![Voice::new("square", square, Loop::Forward)] }
    }

    fn song(file: Vec<u8>) -> Arc<Song> {
        let mut song = Song::read(file).expect("a module");
        while !song.unpack(10) {}
        Arc::new(song)
    }

    fn hear(player: &mut Player, samples: usize) -> Vec<f32> {
        let mut out = vec![[0.0; 2]; samples];
        player.play(&mut out, None, false);
        out.iter().map(|s| s[0] + s[1]).collect()
    }

    fn play(file: Vec<u8>, samples: usize) -> Vec<f32> {
        hear(&mut Player::new(song(file), RATE as u32), samples)
    }

    fn frequency(sound: &[f32]) -> f32 {
        sound.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32 * RATE as f32 / sound.len() as f32
    }

    fn peak(sound: &[f32]) -> f32 {
        sound.iter().fold(0.0, |a, b| a.max(b.abs()))
    }

    #[test]
    fn plays_the_right_pitch() {
        // C-4 is 8363 Hz / 32, C-5 twice that; on an Amiga 8287 Hz.
        for (note, hz) in [(49, 261.3), (61, 522.7), (58, 439.5)] {
            let mut sheet = sheet(&[&[cell(note, 1, 0, 0, 0), NONE, NONE, NONE, NONE, NONE, NONE, NONE]]);
            let near = |file, hz: f32| {
                let got = frequency(&play(file, 7 * ROW));
                assert!((got - hz).abs() < 3.0, "{got} not {hz}");
            };
            near(sheet.xm(), hz);
            sheet.linear = false;
            near(sheet.xm(), hz);
            near(sheet.module(), hz * 8287.0 / 8363.0);
        }
    }

    #[test]
    fn effects() {
        let cells = [
            cell(49, 1, 0, 0, 0),
            cell(61, 0, 0, 3, 255), // glides to the octave
            NONE,
            NONE,
            cell(0, 0, 0, 12, 0), // volume 0
            cell(49, 1, 0x20, 0, 0), // a quarter
            cell(97, 0, 0, 0, 0),
            NONE,
        ];
        let sound = play(sheet(&[&cells]).xm(), 8 * ROW);
        let row = |i: usize| &sound[i * ROW + 1000..(i + 1) * ROW];
        assert!((frequency(row(3)) - 522.7).abs() < 15.0);
        assert!(peak(row(4)) < 0.001 && peak(row(6)) < 0.001);
        assert!((peak(row(5)) / peak(row(0)) - 0.25).abs() < 0.02);
    }

    /// Both widths of samples sound the same, also undone in small pieces.
    #[test]
    fn wide_samples() {
        let mut sheet = sheet(&[&[cell(49, 1, 0, 0, 0), NONE]]);
        let narrow = play(sheet.xm(), ROW);
        sheet.voices[0].wide = true;
        assert_eq!(play(sheet.xm(), ROW), narrow);
        assert!(peak(&narrow) > 0.9);
    }

    #[test]
    fn knows_its_length_and_its_end() {
        let row = [cell(49, 1, 0, 0, 0), NONE, NONE, NONE];
        // Four rows, two of the second pattern twice, and speed 3 from there on. The third one is never reached.
        let second = [cell(0, 0, 0, 15, 3), cell(0, 0, 0, 14, 0x60), cell(0, 0, 0, 14, 0x61), cell(0, 0, 0, 11, 0)];
        let song = song(sheet(&[&row, &second, &row]).xm());
        assert_eq!(song.length, (4 * 6 + 6 * 3) * 20_000);
        assert_eq!(song.marks.iter().map(|m| m.map(|m| (m.time, m.speed))).collect::<Vec<_>>(), [Some((0, 6)), Some((480_000, 6)), None]);
        let mut player = Player::new(song.clone(), RATE as u32);
        assert_eq!(player.skip(2 * RATE, true), RATE * 84 / 100);
        assert_eq!((player.rounds(), player.now()), (0, (1, 3)));
        player.skip(RATE / 50, false);
        assert_eq!((player.rounds(), player.now(), player.time()), (1, (0, 0), 20_000));
        // From the second pattern it is as far.
        player.seek(1);
        assert_eq!((player.time(), player.now()), (480_000, (1, 0)));
        assert_eq!(player.skip(2 * RATE, true), RATE * 36 / 100);
        player.seek(100);
        assert_eq!(player.now(), (1, 3));
    }

    #[test]
    fn goes_on_from_a_state() {
        let mut sheet = sheet(&[&[cell(49, 1, 0, 4, 0x48), cell(0, 0, 0, 4, 0), cell(53, 1, 0, 0, 0x37), cell(0, 0, 0, 10, 2)]]);
        sheet.voices[0].envelope = vec![(0, 64), (20, 10), (40, 64)];
        let song = song(sheet.xm());
        let mut player = Player::new(song.clone(), RATE as u32);
        hear(&mut player, 12_345);
        let mut state = Vec::new();
        player.keep(&mut state);
        let after = hear(&mut player, 20_000);
        let mut other = Player::new(song.clone(), RATE as u32);
        let mut reader = Reader::new(&state);
        other.keep(&mut reader);
        assert!(!reader.ended && reader.left.is_empty());
        assert_eq!(hear(&mut other, 20_000), after);
        // One that is cut off is noticed, and does no harm.
        let mut reader = Reader::new(&state[..state.len() / 2]);
        other.keep(&mut reader);
        assert!(reader.ended);
        hear(&mut other, 20_000);
    }

    #[test]
    fn waves_and_mutes() {
        let mut player = Player::new(song(sheet(&[&[cell(49, 1, 0, 0, 0), NONE]]).xm()), RATE as u32);
        let mut waves = Waves::default();
        waves.begin(1);
        player.play(&mut [[0.0; 2]; 960], Some(&mut waves), false);
        assert!(waves.of(0).len() == 480 && (63..76).contains(waves.of(0).iter().max().unwrap()));
        assert_eq!((waves.of(1), player.sounds(0)), (&[][..], 1));
        player.muted = 1;
        hear(&mut player, 1100);
        assert_eq!(peak(&hear(&mut player, 500)), 0.0);
    }

    /// The first Soundtrackers' files say nowhere what they are.
    #[test]
    fn finds_early_ones() {
        let cells = [cell(49, 1, 0, 0, 0x37), cell(0, 0, 0, 3, 5), NONE, NONE];
        let mut early = sheet(&[&cells, &cells]);
        early.channels = 4;
        let file = early.early();
        let one = play(file.clone(), 4 * ROW);
        assert!(peak(&one) > 0.5 && one == play(early.module(), 4 * ROW));
        // Its own arpeggio is effect 1.
        early.patterns.iter_mut().for_each(|p| p[..2].copy_from_slice(&[cell(49, 1, 0, 1, 0x37), NONE]));
        let ultimate = play(early.early(), ROW);
        assert_eq!(ultimate, one[..ROW]);
        // Nothing else is taken for one: other files, and those with a single wrong place in the head or the notes.
        let all = [vec![0; 5000], vec![b' '; 5000], early.xm()[60..].to_vec(), include_bytes!("player.rs").to_vec(), file[..2000].to_vec(), [&file[..], &[0; 2000]].concat()];
        assert!(all.into_iter().all(|f| Song::read(f).is_err()));
        for (at, value) in [(3, 1), (45, 70), (44, 1), (470, 0), (470, 200), (480, 64), (480, 9), (600, 0x11), (600, 5), (30, 2)] {
            let mut bad = file.clone();
            bad[at] = value;
            assert!(Song::read(bad).is_err(), "{at}");
        }
    }

    /// `FUZZ=100000 cargo test -p luneo-beam-tune survives` looks longer.
    fn rounds(usual: usize) -> usize {
        std::env::var("FUZZ").ok().and_then(|n| n.parse().ok()).unwrap_or(usual)
    }

    /// Cut or damaged files: an error or odd sounds, never a panic.
    #[test]
    fn survives_damage() {
        let cells = [cell(49, 1, 0, 9, 1), NONE, cell(49, 1, 0xF3, 14, 0x93), cell(97, 1, 0x62, 0, 0x37)];
        let mut sheet = sheet(&[&cells, &cells]);
        sheet.voices[0].envelope = vec![(0, 64), (20, 10), (40, 64)];
        for good in [sheet.xm(), sheet.module()] {
            for len in (0..good.len()).step_by(3) {
                // The end of the samples may be missing.
                assert!(Song::read(good[..len].to_vec()).is_err() || len + 5000 > good.len());
            }
            let mut random = 1u32;
            for _ in 0..rounds(3000) {
                let mut bad = good.clone();
                for _ in 0..4 {
                    random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    // Half of it where the numbers are.
                    let at = (random >> 8) as usize % if random >> 31 == 0 { bad.len() } else { bad.len().min(1300) };
                    bad[at] = [random as u8, 0xFF, 0x7F, 0][(random >> 6) as usize % 4];
                }
                if let Ok(mut song) = Song::read(bad) {
                    while !song.unpack(usize::MAX) {}
                    let mut player = Player::new(Arc::new(song), RATE as u32);
                    hear(&mut player, 3000);
                    player.seek(1);
                    hear(&mut player, 3000);
                }
            }
        }
    }

    /// A state with wrong numbers in it, as from another version.
    #[test]
    fn survives_wrong_states() {
        let cells = [cell(49, 1, 0, 9, 1), cell(50, 1, 0x62, 27, 0x92), cell(49, 1, 0xF3, 14, 0x93), cell(97, 1, 0x62, 0, 0x37), cell(49, 1, 0, 7, 0x44), cell(0, 0, 0, 14, 0x61), cell(0, 0, 0, 29, 0x11)];
        let mut sheet = sheet(&[&cells, &cells]);
        sheet.voices[0].envelope = vec![(0, 64), (20, 10), (40, 64)];
        let mut random = 7u32;
        let mut next = |most: usize| {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (random >> 8) as usize % most
        };
        for file in [sheet.xm(), sheet.module()] {
            let mut player = Player::new(song(file), RATE as u32);
            for _ in 0..rounds(2000) {
                hear(&mut player, 960);
                let mut state = Vec::new();
                player.keep(&mut state);
                for _ in 0..next(4) {
                    let at = next(state.len());
                    state[at] = [0xFF, 0x7F, 0x80, next(256) as u8][next(4)];
                }
                let mut other = player.clone();
                other.keep(&mut Reader::new(&state));
                let start = std::time::Instant::now();
                hear(&mut other, 3000);
                other.seek(1);
                hear(&mut other, 3000);
                assert!(start.elapsed().as_millis() < 500);
            }
        }
    }
}
