//! One channel: what its notes and effects do from tick to tick, and its samples.

use crate::SINE;
use crate::keep::{Keep, Kept, keep};
use crate::song::{AMIGA, Cell, HIGHEST_PERIOD, Instrument, Loop, SEMITONE, Sample, Song};

pub const KEY_OFF: u8 = 97;
/// Per sample, for a new volume and for what a note cuts off: hard steps click, but more than 1 ms takes the bite away.
const RAMP: f32 = 1.0 / 48.0;
/// Of a note that was let go.
const FULL: i32 = 32_768;

#[derive(Clone, Copy, Default)]
pub struct Channel {
    cell: Cell,
    /// The last one that was named, from 1.
    instrument: u8,
    /// What sounds: the instrument from 1, and the sample in the list of all.
    pub sounding: u8,
    sample: u16,
    pub playing: bool,
    backwards: bool,
    /// Whether it went around at least once.
    looped: bool,
    /// A note began in this tick: at full volume at once.
    fresh: bool,
    released: bool,
    /// In samples from the sample's start, 32 bits behind the point.
    at: u64,
    step: u64,
    volume: i32,
    pan: u8,
    period: i32,
    target: i32,
    /// Added to the period by vibrato, to the volume by tremolo.
    bend: i32,
    tremble: i32,
    /// Semitones of the arpeggio.
    arpeggio: i32,
    // The last values other than 0 of the effects that remember them.
    up: u8,
    down: u8,
    glide: u8,
    slide: u8,
    offset: u8,
    retrigger: u8,
    vibrato_speed: u8,
    vibrato_depth: u8,
    vibrato_at: u8,
    tremolo_speed: u8,
    tremolo_depth: u8,
    tremolo_at: u8,
    fine_up: u8,
    fine_down: u8,
    finest_up: u8,
    finest_down: u8,
    fine_louder: u8,
    fine_softer: u8,
    pan_slide: u8,
    loudness_slide: u8,
    tremor: u8,
    /// Shapes of vibrato and tremolo: sine, saw, square; 4 and more go on at a new note.
    shapes: [u8; 2],
    /// Glides go in semitones.
    steps: bool,
    retrigger_count: u8,
    tremor_count: u8,
    quiet: bool,
    volume_tick: u16,
    pan_tick: u16,
    fade_out: i32,
    /// The instrument's own vibrato: how far it goes by now, and where it is.
    own_depth: i32,
    own_at: u8,
    gain: [f32; 2],
    want: [f32; 2],
    last: [f32; 2],
    /// Of the note before, on its way to zero.
    tail: [f32; 2],
    fade: f32,
}

/// A value other than 0 takes the place of the old one; with `always` 0 does so, too, as ProTracker does it for most effects.
fn remember(memory: &mut u8, value: u8, always: bool) {
    if value > 0 || always {
        *memory = value;
    }
}

/// -255 to 255.
fn wave(shape: u8, at: u8) -> i32 {
    match shape & 3 {
        // The table goes to 127, FT2's to 255.
        0 => SINE[at as usize] as i32 * 2,
        1 => at as i8 as i32 * 2,
        _ => if at < 128 { 255 } else { -255 },
    }
}

impl Channel {
    pub fn new(pan: u8) -> Self {
        Self { pan, fade_out: FULL, quiet: true, ..Self::default() }
    }

    /// Silent, but what sounds now fades.
    pub fn stop(&mut self, pan: u8) {
        *self = Self { tail: self.last, fade: 1.0, last: self.last, ..Self::new(pan) };
    }

    /// The first tick of a row.
    pub fn begin(&mut self, cell: Cell, song: &Song) {
        let Cell { effect, value, .. } = cell;
        self.cell = cell;
        (self.arpeggio, self.bend) = (0, 0);
        // Tremolo and tremor stay where they were for the first tick.
        if !matches!(effect, 7 | 29) {
            self.tremble = 0;
        }
        let is_mod = song.is_mod;
        // Unless the note comes late.
        if !(effect == 14 && value >> 4 == 13 && value & 15 > 0) {
            self.strike(song);
        }
        let (high, low) = (value >> 4, value & 15);
        match effect {
            1 => remember(&mut self.up, value, is_mod),
            2 => remember(&mut self.down, value, is_mod),
            3 => remember(&mut self.glide, value, false),
            4 => {
                remember(&mut self.vibrato_speed, high, false);
                remember(&mut self.vibrato_depth, low, false);
                self.bend(is_mod);
            }
            5 | 10 => remember(&mut self.slide, value, is_mod),
            6 => {
                remember(&mut self.slide, value, is_mod);
                self.bend(is_mod);
            }
            7 => {
                remember(&mut self.tremolo_speed, high, false);
                remember(&mut self.tremolo_depth, low, false);
            }
            // On an Amiga it does nothing, and some songs used it for something else.
            8 if song.channels != 4 || !is_mod => self.pan = value,
            12 => self.volume = value.min(64) as i32,
            14 => self.fine(high, low, song),
            17 => remember(&mut self.loudness_slide, value, false),
            20 if value == 0 => self.release(song),
            21 => (self.volume_tick, self.pan_tick) = (value as u16, value as u16),
            25 => remember(&mut self.pan_slide, value, false),
            27 => {
                let old = self.retrigger;
                let half = |mask: u8| if value & mask > 0 { value & mask } else { old & mask };
                self.retrigger = half(0xF0) | half(0x0F);
                if cell.volume == 0 {
                    self.count_retrigger();
                }
            }
            29 => remember(&mut self.tremor, value, false),
            33 if high == 1 => {
                remember(&mut self.finest_up, low, false);
                self.shift(-(self.finest_up as i32), song);
            }
            33 if high == 2 => {
                remember(&mut self.finest_down, low, false);
                self.shift(self.finest_down as i32, song);
            }
            _ => {}
        }
    }

    /// Effects E1 to EF on the first tick.
    fn fine(&mut self, kind: u8, low: u8, song: &Song) {
        let is_mod = song.is_mod;
        match kind {
            1 => {
                remember(&mut self.fine_up, low, is_mod);
                self.shift(-(self.fine_up as i32) * 4, song);
            }
            2 => {
                remember(&mut self.fine_down, low, is_mod);
                self.shift(self.fine_down as i32 * 4, song);
            }
            3 => self.steps = low > 0,
            4 => self.shapes[0] = low,
            7 => self.shapes[1] = low,
            8 if is_mod && song.channels != 4 => self.pan = low * 17,
            10 => {
                remember(&mut self.fine_louder, low, is_mod);
                self.volume = (self.volume + self.fine_louder as i32).min(64);
            }
            11 => {
                remember(&mut self.fine_softer, low, is_mod);
                self.volume = (self.volume - self.fine_softer as i32).max(0);
            }
            12 if low == 0 => self.volume = 0,
            _ => {}
        }
    }

    /// The note, the instrument and the volume of the row.
    fn strike(&mut self, song: &Song) {
        let Cell { note, instrument, volume, effect, value, period } = self.cell;
        let named = (1..=song.instruments.len()).contains(&(instrument as usize));
        if named {
            self.instrument = instrument;
        }
        if note == KEY_OFF {
            self.release(song);
        } else if (1..KEY_OFF).contains(&note) {
            // FastTracker glides with the sample that sounds, ProTracker tunes for the new one.
            let glides = (matches!(effect, 3 | 5) || volume >> 4 == 15) && self.playing;
            let index = if glides && !song.is_mod { Some(self.sample as usize) } else { song.sample_for(self.instrument, note) };
            match index.and_then(|i| song.samples.get(i).map(|s| (i, s))) {
                None => self.end(),
                Some((index, sample)) => {
                    let fine = match (effect, value >> 4) {
                        (14, 5) if song.is_mod => (value << 4) as i8,
                        (14, 5) => ((value & 15) << 4).wrapping_sub(128) as i8,
                        _ => sample.fine,
                    };
                    self.target = if song.linear {
                        HIGHEST_PERIOD - (note as i32 - 1 + sample.relative as i32) * SEMITONE - fine as i32 / 2
                    } else if song.is_mod {
                        (period as f32 * ratio(-(fine as i32) / 2) + 0.5) as i32 * AMIGA
                    } else {
                        (1712.0 * ratio((49 - note as i32 - sample.relative as i32) * SEMITONE - fine as i32 / 2) + 0.5) as i32
                    };
                    if !glides {
                        self.period = self.target;
                        (self.sample, self.sounding) = (index as u16, self.instrument);
                        if effect == 9 && value > 0 {
                            self.offset = value;
                        }
                        self.trigger(if effect == 9 { self.offset as u32 * 256 } else { 0 });
                        if (self.at >> 32) >= sample.end as u64 {
                            if song.is_mod && sample.kind != Loop::None {
                                self.at = (sample.loop_start as u64) << 32;
                            } else {
                                self.playing = false;
                            }
                        }
                        self.retrigger_count = 0;
                        if self.shapes[0] < 4 {
                            self.vibrato_at = 0;
                        }
                        if self.shapes[1] < 4 {
                            self.tremolo_at = 0;
                        }
                    }
                }
            }
        }
        if named {
            let index = if song.is_mod { song.sample_for(instrument, 1) } else { Some(self.sample as usize) };
            if let Some(sample) = index.and_then(|i| song.samples.get(i)) {
                self.volume = sample.volume as i32;
                self.pan = sample.pan.unwrap_or(self.pan);
            }
            if note != KEY_OFF {
                (self.released, self.fade_out) = (false, FULL);
                (self.volume_tick, self.pan_tick, self.own_at) = (0, 0, 0);
                self.own_depth = match self.own(song) {
                    Some(&Instrument { vibrato: [_, 0, depth, _], .. }) => (depth as i32) << 8,
                    _ => 0,
                };
            }
        }
        let low = volume & 15;
        match volume >> 4 {
            1..=4 => self.volume = volume as i32 - 0x10,
            5 if low == 0 => self.volume = 64,
            8 => self.volume = (self.volume - low as i32).max(0),
            9 => self.volume = (self.volume + low as i32).min(64),
            10 => remember(&mut self.vibrato_speed, low, false),
            11 => remember(&mut self.vibrato_depth, low, false),
            12 => self.pan = low << 4,
            15 => remember(&mut self.glide, low << 4, false),
            _ => {}
        }
    }

    /// The instrument that sounds.
    fn own<'a>(&self, song: &'a Song) -> Option<&'a Instrument> {
        song.instruments.get((self.sounding as usize).checked_sub(1)?)
    }

    fn release(&mut self, song: &Song) {
        self.released = true;
        if self.own(song).is_none_or(|i| i.volume.is_none()) {
            self.volume = 0;
        }
    }

    fn trigger(&mut self, offset: u32) {
        (self.tail, self.fade) = (self.last, 1.0);
        (self.at, self.playing, self.backwards, self.looped, self.fresh) = ((offset as u64) << 32, true, false, false, true);
    }

    /// Fades out, as it may not end at zero.
    fn end(&mut self) {
        if self.playing {
            self.playing = false;
            (self.tail, self.fade) = (self.last, 1.0);
        }
    }

    /// Every tick but the first of a row.
    pub fn go_on(&mut self, tick: u32, speed: u32, song: &Song) {
        let Cell { effect, value, volume, .. } = self.cell;
        let (high, low) = (value >> 4, value & 15);
        match volume >> 4 {
            6 => self.volume = (self.volume - (volume & 15) as i32).max(0),
            7 => self.volume = (self.volume + (volume & 15) as i32).min(64),
            11 => self.vibrate(),
            13 => self.pan = self.pan.saturating_sub(volume & 15),
            14 => self.pan = self.pan.saturating_add(volume & 15),
            15 => self.glide(),
            _ => {}
        }
        match effect {
            0 if value > 0 => {
                // FT2 counts down.
                self.arpeggio = match if song.is_mod { tick } else { speed - tick } % 3 {
                    0 => 0,
                    1 => high,
                    _ => low,
                } as i32;
            }
            1 => self.shift(-(self.up as i32) * 4, song),
            2 => self.shift(self.down as i32 * 4, song),
            3 => self.glide(),
            4 => self.vibrate(),
            5 => {
                self.glide();
                self.slide();
            }
            6 => {
                self.vibrate();
                self.slide();
            }
            7 => {
                self.tremble = wave(self.shapes[1], self.tremolo_at) * self.tremolo_depth as i32 / 64;
                self.tremolo_at = self.tremolo_at.wrapping_add(self.tremolo_speed * 4);
            }
            10 => self.slide(),
            14 => match high {
                9 if low > 0 && tick.is_multiple_of(low as u32) => self.trigger(0),
                12 if low as u32 == tick => self.volume = 0,
                13 if low as u32 == tick => self.strike(song),
                _ => {}
            },
            20 if value as u32 == tick => self.release(song),
            25 => {
                let (right, left) = (self.pan_slide >> 4, self.pan_slide & 15);
                self.pan = if right > 0 { self.pan.saturating_add(right) } else { self.pan.saturating_sub(left) };
            }
            27 => self.count_retrigger(),
            29 => {
                // So many ticks on, then so many off.
                match self.tremor_count {
                    0 => {
                        self.quiet = !self.quiet;
                        self.tremor_count = if self.quiet { self.tremor & 15 } else { self.tremor >> 4 };
                    }
                    _ => self.tremor_count -= 1,
                }
                self.tremble = if self.quiet { -64 } else { 0 };
            }
            _ => {}
        }
    }

    /// By how much the loudness of everything changes on this tick.
    pub fn loudness(&self) -> i32 {
        match (self.cell.effect, self.loudness_slide >> 4, self.loudness_slide & 15) {
            (17, 0, down) => -(down as i32),
            (17, up, _) => up as i32,
            _ => 0,
        }
    }

    fn shift(&mut self, by: i32, song: &Song) {
        self.period = (self.period + by).clamp(song.range.0.max(1), song.range.1);
    }

    fn glide(&mut self) {
        let way = self.glide as i32 * 4;
        self.period += (self.target - self.period).clamp(-way, way);
    }

    fn slide(&mut self) {
        let (up, down) = (self.slide >> 4, self.slide & 15);
        self.volume = (self.volume + if up > 0 { up as i32 } else { -(down as i32) }).clamp(0, 64);
    }

    /// As in MilkyTracker the first tick of a row has the vibrato already, but doesn't move it on. ProTracker's hasn't.
    fn bend(&mut self, not: bool) {
        if !not {
            self.bend = wave(self.shapes[0], self.vibrato_at) * self.vibrato_depth as i32 / 32;
        }
    }

    fn vibrate(&mut self) {
        self.bend(false);
        self.vibrato_at = self.vibrato_at.wrapping_add(self.vibrato_speed * 4);
    }

    fn count_retrigger(&mut self) {
        self.retrigger_count += 1;
        if self.retrigger_count < self.retrigger & 15 {
            return;
        }
        self.retrigger_count = 0;
        let v = self.volume;
        self.volume = match self.retrigger >> 4 {
            i @ 1..=5 => v - (1 << (i - 1)),
            6 => v * 2 / 3,
            7 => v / 2,
            i @ 9..=13 => v + (1 << (i - 9)),
            14 => v * 3 / 2,
            15 => v * 2,
            _ => v,
        }
        .clamp(0, 64);
        self.trigger(0);
    }

    /// Volume and pitch for the mixer, once per tick. `loudness`: of everything, up to 64. `width`: how far apart the sides are, of 100.
    pub fn update(&mut self, song: &Song, loudness: u8, width: u8, muted: bool, rate: u32) {
        let mut volume = (self.volume + self.tremble).clamp(0, 64) as f32 / 64.0;
        let mut pan = self.pan as i32;
        let mut own = 0;
        if let Some(instrument) = self.own(song) {
            if let Some(envelope) = &instrument.volume {
                volume *= envelope.at(self.volume_tick) / 64.0;
                self.volume_tick = envelope.after(self.volume_tick, self.released);
            }
            if let Some(envelope) = &instrument.pan {
                pan += ((envelope.at(self.pan_tick) - 32.0) * (128 - (pan - 128).abs()) as f32 / 32.0) as i32;
                self.pan_tick = envelope.after(self.pan_tick, self.released);
            }
            if self.released {
                volume *= self.fade_out as f32 / FULL as f32;
                self.fade_out = (self.fade_out - instrument.fade as i32).max(0);
            }
            own = self.own_vibrato(instrument);
        }
        if loudness < 64 {
            volume *= loudness as f32 / 64.0;
        }
        if muted {
            volume = 0.0;
        }
        pan = (128 + (pan - 128) * width as i32 / 100).clamp(0, 256);
        // Straight, as MilkyTracker and OpenMPT do; FT2 itself takes the square root.
        self.want = [256 - pan, pan].map(|part| volume * part as f32 / 128.0);
        if core::mem::take(&mut self.fresh) {
            self.gain = self.want;
        }
        let period = self.period + self.bend + own;
        self.step = if song.linear {
            let period = if self.steps && matches!(self.cell.effect, 3 | 5) { (period + SEMITONE / 2) / SEMITONE * SEMITONE } else { period };
            step((period - self.arpeggio * SEMITONE).clamp(0, HIGHEST_PERIOD), rate)
        } else {
            // An Amiga in Europe, and what FastTracker makes of it.
            let clock = if song.is_mod { 3_546_895.0 * AMIGA as f32 } else { 8363.0 * 1712.0 };
            if period < 28 && !song.is_mod {
                // Slid out of what can be heard.
                self.want = [0.0; 2];
            }
            let period = period.max(28) as f32 * ratio(-self.arpeggio * SEMITONE);
            ((clock / period / rate as f32 * 16_777_216.0) as u64) << 8
        };
    }

    /// The vibrato that belongs to the instrument.
    fn own_vibrato(&mut self, instrument: &Instrument) -> i32 {
        let [shape, sweep, depth, speed] = instrument.vibrato;
        if depth == 0 {
            return 0;
        }
        let most = (depth as i32) << 8;
        if sweep > 0 && !self.released {
            self.own_depth = (self.own_depth + most / sweep as i32).min(most);
        }
        self.own_at = self.own_at.wrapping_add(speed);
        let at = self.own_at;
        let wave = match shape {
            0 => -(SINE[at as usize] as i32) / 2,
            1 => if at < 128 { -64 } else { 64 },
            2 => at as i8 as i32 / 2,
            _ => -(at as i8 as i32) / 2,
        };
        (wave * self.own_depth) >> 14
    }

    /// The sample at a place around the current one, as the loop joins them.
    fn near(&self, at: i64, sample: &Sample, data: &[u8]) -> f32 {
        let (start, end) = (sample.loop_start as i64, sample.end as i64);
        let at = match sample.kind {
            Loop::Forward if at >= end => start + (at - end) % (end - start),
            Loop::PingPong if at >= end => (2 * end - 1 - at).max(start),
            Loop::Forward if at < start && self.looped => (end + at - start).max(start),
            Loop::PingPong if at < start && self.looped => (2 * start - 1 - at).min(end - 1),
            _ => at,
        };
        // Silence before the start and behind the end.
        if !(0..end).contains(&at) {
            return 0.0;
        }
        if sample.wide {
            data.get(at as usize * 2..).and_then(|d| d.first_chunk()).map_or(0.0, |two| i16::from_le_bytes(*two) as f32)
        } else {
            data.get(at as usize).map_or(0.0, |b| *b as i8 as f32)
        }
    }

    /// Adds its next samples to `out`, and gives each to `tap`.
    pub fn mix(&mut self, song: &Song, out: &mut [[f32; 2]], mut tap: impl FnMut(usize, [f32; 2])) {
        if !self.playing && self.fade == 0.0 {
            self.last = [0.0; 2];
            return;
        }
        let none = Sample::default();
        let sample = song.samples.get(self.sample as usize).unwrap_or(&none);
        let data = song.data(sample);
        for (i, sum) in out.iter_mut().enumerate() {
            let value = self.next(sample, data);
            for (side, sum) in sum.iter_mut().enumerate() {
                let difference = self.want[side] - self.gain[side];
                self.gain[side] += difference.clamp(-RAMP, RAMP);
                let now = value * self.gain[side] + self.tail[side] * self.fade;
                self.last[side] = now;
                *sum += now;
            }
            self.fade = (self.fade - RAMP).max(0.0);
            tap(i, self.last);
        }
    }

    #[inline]
    fn next(&mut self, sample: &Sample, data: &[u8]) -> f32 {
        let index = (self.at >> 32) as u32;
        if !self.playing || index >= sample.end {
            return 0.0;
        }
        // Nearly always all four lie side by side.
        let first = if self.looped { sample.loop_start } else { 0 };
        let from = (index as usize).saturating_sub(1);
        let [a, b, c, d] = match () {
            _ if index <= first || index + 2 >= sample.end => [-1, 0, 1, 2].map(|i| self.near(index as i64 + i, sample, data)),
            _ if sample.wide => match data.get(from * 2..).and_then(|d| d.first_chunk::<8>()) {
                Some(all) => [0, 2, 4, 6].map(|i| i16::from_le_bytes([all[i], all[i + 1]]) as f32),
                None => [0.0; 4],
            },
            _ => data.get(from..).and_then(|d| d.first_chunk::<4>()).map_or([0.0; 4], |all| all.map(|b| b as i8 as f32)),
        };
        let part = self.at as u32 as f32 / 4_294_967_296.0;
        // A cubic through the samples (Catmull-Rom): straight lines would dull the highs.
        let value = b + 0.5 * part * (c - a + part * (2.0 * a - 5.0 * b + 4.0 * c - d + part * (3.0 * (b - c) + d - a)));
        let value = value * if sample.wide { 1.0 / 32768.0 } else { 1.0 / 128.0 };

        let (start, end) = ((sample.loop_start as u64) << 32, (sample.end as u64) << 32);
        if self.backwards {
            if self.at >= start + self.step {
                self.at -= self.step;
            } else {
                self.at = (2 * start + self.step - self.at).min(end - 1);
                self.backwards = false;
            }
        } else {
            self.at += self.step;
            if self.at >= end {
                self.looped = true;
                match sample.kind {
                    Loop::None => self.end(),
                    Loop::Forward => self.at = start + (self.at - end) % (end - start),
                    Loop::PingPong => {
                        self.at = end - 1 - (self.at - end) % (end - start);
                        self.backwards = true;
                    }
                }
            }
        }
        value
    }
}

/// 2^(height / 768): 64 per semitone.
fn ratio(height: i32) -> f32 {
    /// 2^(i/12).
    const SEMITONES: [f32; 12] = [
        1.0, 1.059_463_1, 1.122_462, 1.189_207_1, 1.259_921, 1.334_839_9, core::f32::consts::SQRT_2, 1.498_307_1, 1.587_401_1, 1.681_792_8, 1.781_797_4,
        1.887_748_6,
    ];
    const LN2: f32 = core::f32::consts::LN_2;
    let (semitone, x) = (height.div_euclid(SEMITONE), height.rem_euclid(SEMITONE) as f32 * (LN2 / 768.0));
    // e^x, exact enough that voices in unison stay in phase.
    let part = SEMITONES[semitone.rem_euclid(12) as usize] * (1.0 + x + x * x / 2.0 + x * x * x / 6.0);
    part * f32::from_bits(((127 + semitone.div_euclid(12).clamp(-64, 64)) as u32) << 23)
}

/// Samples per output sample, 32 bits behind the point: 8363 Hz for the C-4, 768 units per octave.
fn step(period: i32, rate: u32) -> u64 {
    // The C-4 is note 48.
    let height = HIGHEST_PERIOD - period;
    let octaves = height / (12 * SEMITONE) - 4;
    let unit = (8363.0 / rate as f32 * ratio(height % (12 * SEMITONE)) * 16_777_216.0) as u64;
    if octaves >= 0 { unit << 8 << octaves } else { unit << 8 >> -octaves }
}

impl Kept for Cell {
    fn keep(&mut self, to: &mut dyn Keep) {
        keep!(to; self.note, self.instrument, self.volume, self.effect, self.value, self.period);
    }
}

impl Kept for Channel {
    fn keep(&mut self, to: &mut dyn Keep) {
        keep!(
            to; self.cell, self.instrument, self.sounding, self.sample, self.playing, self.backwards, self.looped, self.fresh, self.released, self.at, self.step,
            self.volume, self.pan, self.period, self.target, self.bend, self.tremble, self.arpeggio, self.up, self.down, self.glide, self.slide, self.offset,
            self.retrigger, self.vibrato_speed, self.vibrato_depth, self.vibrato_at, self.tremolo_speed, self.tremolo_depth, self.tremolo_at, self.fine_up,
            self.fine_down, self.finest_up, self.finest_down, self.fine_louder, self.fine_softer, self.pan_slide, self.loudness_slide, self.tremor, self.shapes,
            self.steps, self.retrigger_count, self.tremor_count, self.quiet, self.volume_tick, self.pan_tick, self.fade_out, self.own_depth, self.own_at, self.gain,
            self.want, self.last, self.tail, self.fade,
        );
        // Nothing may overflow. None of them ever is that large.
        const MOST: i32 = 1 << 16;
        for n in [&mut self.volume, &mut self.period, &mut self.target, &mut self.bend, &mut self.tremble, &mut self.fade_out, &mut self.own_depth] {
            *n = (*n).clamp(-MOST, MOST);
        }
        (self.at, self.step) = (self.at.min(1 << 62), self.step.min(1 << 60));
        [&mut self.vibrato_speed, &mut self.vibrato_depth, &mut self.tremolo_speed, &mut self.tremolo_depth].into_iter().for_each(|n| *n &= 15);
        (self.arpeggio, self.retrigger_count) = (self.arpeggio.clamp(0, 15), self.retrigger_count.min(15));
    }
}
