//! Twelve voices, each a sine whose phase another sine moves, and a tune for them. Once a picture somebody plays the voices; between
//! two pictures they are only computed.

use alloc::vec::Vec;

use crate::keep::{Io, Keep, numbers};
use crate::math::{ONE, sin};
use crate::world::Event;

numbers!(Voice {
    /// In 1/64 Hz.
    pitch,
    /// Parts of 256 that it keeps with every picture.
    slide,
    /// Of the other sine to this one, in quarters.
    ratio,
    /// How far it moves the phase, of 256; and how much stays with every picture.
    colour, dull,
    volume, fall,
    /// 0 left, 256 right.
    side,
    /// Noise instead of a sine.
    rough,
    /// Pictures until it begins.
    wait,
    /// Where the last picture ended.
    last, phase, other, hold,
});

/// Which voice plays what; the effects take turns with the last ones.
const BASS: usize = 0;
const ARP: usize = 1;
const ECHO: usize = 2;
const LEAD: usize = 3;
const PADS: usize = 4;
const DRUM: usize = 6;
const HAT: usize = 7;
const EFFECTS: usize = 8;
const VOICES: usize = 16;

/// One bar each, the notes from below.
const CHORDS: [[i32; 5]; 8] = [
    [50, 57, 60, 64, 65],
    [46, 57, 62, 65, 69],
    [53, 57, 60, 64, 67],
    [48, 55, 60, 64, 67],
    [43, 58, 62, 65, 69],
    [46, 58, 62, 65, 70],
    [50, 57, 62, 65, 69],
    [45, 55, 61, 64, 67],
];
const WALK: [usize; 16] = [1, 3, 4, 2, 3, 4, 1, 3, 2, 4, 3, 1, 4, 2, 3, 4];
/// Eighths; 0 lets the one before sound.
const MELODY: [[i32; 8]; 8] = [
    [69, 0, 0, 65, 0, 67, 69, 0],
    [70, 0, 69, 0, 65, 0, 62, 0],
    [69, 0, 0, 72, 0, 69, 67, 0],
    [67, 0, 64, 0, 67, 0, 0, 0],
    [70, 0, 0, 67, 0, 70, 74, 0],
    [74, 0, 72, 0, 70, 0, 65, 0],
    [69, 0, 0, 74, 0, 72, 69, 0],
    [67, 0, 64, 0, 61, 0, 64, 0],
];
const BASSLINE: [i32; 16] = [1, 0, 0, 1, 0, 0, 1, 0, 1, 0, 0, 1, 0, 2, 1, 0];

/// How much of the tune plays.
pub const CALM: i32 = 0;
pub const FULL: i32 = 1;
pub const HURRY: i32 = 2;
pub const DARK: i32 = 3;

numbers!(Tune { step, count, turn });

#[derive(Clone, Debug)]
pub struct Sound {
    voices: [Voice; VOICES],
    tune: Tune,
}

impl Default for Sound {
    fn default() -> Self {
        Self { voices: [Voice::default(); VOICES], tune: Tune::default() }
    }
}

impl Keep for Sound {
    fn keep(&mut self, io: &mut Io) -> Option<()> {
        self.voices.iter_mut().try_for_each(|v| v.keep(io))?;
        self.tune.keep(io)
    }
}

/// Of a key as MIDI counts them, in 1/64 Hz.
fn pitch(note: i32) -> i32 {
    // From C9 on.
    const TOP: [i32; 12] = [535809, 567670, 601425, 637188, 675077, 715219, 757748, 802806, 850543, 901120, 954703, 1011473];
    TOP[note.rem_euclid(12) as usize] >> (10 - note.div_euclid(12)).clamp(0, 20)
}

impl Sound {
    fn play(&mut self, voice: usize, new: Voice) {
        let old = self.voices[voice];
        // It goes on where it is: a jump would click.
        self.voices[voice] = Voice { last: old.last, phase: old.phase, other: old.other, hold: old.hold, ..new };
    }

    fn effect(&mut self, new: Voice) {
        self.play(EFFECTS + self.tune.turn as usize % (VOICES - EFFECTS), new);
        self.tune.turn = (self.tune.turn + 1) & 7;
    }

    fn chord(&self) -> [i32; 5] {
        CHORDS[self.tune.step as usize / 16 % 8]
    }

    /// Starts the tune anew.
    pub fn from_the_start(&mut self) {
        (self.tune.step, self.tune.count) = (0, 0);
    }

    pub fn hear(&mut self, event: Event) {
        let bell = Voice { slide: 256, ratio: 14, colour: 150, dull: 225, volume: 5200, fall: 232, side: 128, ..Voice::default() };
        let chord = self.chord();
        match event {
            // In the harmony of the tune, longer the more there were.
            Event::Catch(n) => {
                for i in 0..(n + 1).min(8) {
                    let note = chord[1 + i as usize % 4] + 12 + 12 * (i / 4);
                    self.effect(Voice { pitch: pitch(note), wait: 1 + 4 * i, side: if i % 2 == 0 { 70 } else { 186 }, ..bell });
                }
                self.effect(Voice { pitch: 120 * 64, slide: 238, ratio: 4, colour: 60, dull: 200, volume: 6500, fall: 225, side: 128, wait: 1, ..Voice::default() });
            }
            Event::Empty => self.effect(Voice { pitch: 330 * 64, slide: 244, ratio: 4, colour: 40, dull: 220, volume: 3500, fall: 215, side: 128, wait: 1, ..Voice::default() }),
            Event::Broken => {
                for i in 0..3 {
                    self.effect(Voice { pitch: pitch(63 - 6 * i), slide: 254, ratio: 5, colour: 230, dull: 246, volume: 4600, fall: 236, side: 90 + 38 * i, wait: 1 + 5 * i, ..Voice::default() });
                }
            }
            Event::Dash => self.effect(Voice { pitch: 1500 * 64, slide: 268, rough: 1, volume: 3600, fall: 226, side: 128, wait: 1, ..Voice::default() }),
            Event::Burn => self.effect(Voice { pitch: 5200 * 64, slide: 246, rough: 1, volume: 3000, fall: 232, side: 128, wait: 1, ..Voice::default() }),
            Event::Die => {
                self.effect(Voice { pitch: 2600 * 64, slide: 246, rough: 1, volume: 9000, fall: 244, side: 128, wait: 1, ..Voice::default() });
                self.effect(Voice { pitch: 300 * 64, slide: 246, ratio: 6, colour: 256, dull: 246, volume: 8000, fall: 246, side: 128, wait: 1, ..Voice::default() });
            }
            Event::Clear => {
                for (i, note) in (0..).zip([62, 65, 69, 74, 77, 81, 86]) {
                    self.effect(Voice { pitch: pitch(note), wait: 1 + 5 * i, fall: 242, side: 40 + 29 * i, ..bell });
                }
            }
            Event::Life => {
                for (i, note) in (0..).zip([81, 86, 88, 93]) {
                    self.effect(Voice { pitch: pitch(note), wait: 1 + 4 * i, fall: 238, ..bell });
                }
            }
            Event::Hurry => {
                for i in 0..4 {
                    self.effect(Voice { pitch: pitch(if i % 2 == 0 { 81 } else { 75 }), slide: 256, ratio: 8, colour: 120, dull: 240, volume: 4200, fall: 236, side: 128, wait: 1 + 9 * i, ..Voice::default() });
                }
            }
        }
    }

    fn go_on(&mut self, mood: i32) {
        self.tune.count -= 1;
        if self.tune.count > 0 {
            return;
        }
        self.tune.count = if mood == HURRY { 6 } else { 7 };
        let step = self.tune.step as usize;
        self.tune.step = (self.tune.step + 1) % 256;
        let (at, bar) = (step % 16, step / 16);
        let chord = CHORDS[bar % 8];
        let full = mood == FULL || mood == HURRY;
        let pluck = |note, volume, side| Voice { pitch: pitch(note), slide: 256, ratio: 4, colour: 130, dull: 205, volume, fall: 226, side, ..Voice::default() };
        if mood != DARK {
            let high = |step: usize| CHORDS[step / 16 % 8][WALK[step % 16]] + 12;
            self.play(ARP, pluck(high(step), 2300, 60));
            // What it played three steps ago, on the other side.
            self.play(ECHO, pluck(high((step + 253) % 256), 1100, 215));
        }
        if at == 0 {
            for (i, side) in [(0, 40), (1, 216)] {
                self.play(PADS + i, Voice { pitch: pitch(chord[2 + i]), slide: 256, ratio: 4, colour: 50, dull: 252, volume: 1900, fall: 253, side, ..Voice::default() });
            }
        }
        let bass = BASSLINE[at];
        if (full && bass > 0) || (!full && at == 0) {
            let note = chord[0] - 12 + 12 * (bass == 2) as i32;
            self.play(BASS, Voice { pitch: pitch(note), slide: 256, ratio: 4, colour: 150, dull: 215, volume: 6500, fall: if full { 238 } else { 250 }, side: 128, ..Voice::default() });
        }
        let note = MELODY[bar % 8][at / 2];
        if at.is_multiple_of(2) && note > 0 && (bar >= 8 || mood == CALM) && mood != DARK {
            self.play(LEAD, Voice { pitch: pitch(note + 12), slide: 256, ratio: 4, colour: 90, dull: 244, volume: 2700, fall: 248, side: 140, ..Voice::default() });
        }
        if full {
            if matches!(at, 0 | 4 | 8 | 12) {
                self.play(DRUM, Voice { pitch: 150 * 64, slide: 205, ratio: 4, colour: 20, dull: 128, volume: 9500, fall: 222, side: 128, ..Voice::default() });
            }
            if at % 8 == 4 {
                self.play(HAT, Voice { pitch: 6000 * 64, slide: 250, rough: 1, volume: 3300, fall: 205, side: 128, ..Voice::default() });
            } else if at % 4 == 2 || mood == HURRY {
                self.play(HAT, Voice { pitch: 15000 * 64, slide: 256, rough: 1, volume: 1500, fall: 150, side: 170, ..Voice::default() });
            }
        }
    }

    /// The next picture's sound, `count` samples of it.
    pub fn run(&mut self, mood: i32, rate: u32, count: usize, out: &mut Vec<[i16; 2]>) {
        self.go_on(mood);
        let begin = out.len();
        let mut mix = [[0i32; 2]; 1024];
        let mix = &mut mix[..count.min(1024)];
        for v in &mut self.voices {
            let peak = if v.wait > 1 { 0 } else { v.volume };
            let playing = v.wait <= 1;
            v.wait = (v.wait - 1).max(0);
            let end = if playing { (v.volume * v.fall) >> 8 } else { (v.last * 200) >> 8 };
            if playing {
                v.volume = end;
            }
            if rate > 0 && (v.last > 0 || peak > 0) {
                v.render(mix, rate, if playing { peak } else { end }, end);
            }
            // The same without sound: only then a copy without it is no other game.
            v.last = end;
            if playing {
                v.pitch = ((v.pitch * v.slide) >> 8).min(1 << 20);
                v.colour = (v.colour * v.dull) >> 8;
            }
        }
        if rate == 0 {
            return;
        }
        // Loud places are bent, not cut.
        let bend = |s: i32| {
            let s = s * 3 / 2;
            if s.abs() > 18000 { s.signum() * (18000 + (s.abs() - 18000) / 3) } else { s }.clamp(-32000, 32000) as i16
        };
        out.extend(mix.iter().map(|s| s.map(bend)));
        out.resize(begin + count, [0; 2]);
    }
}

impl Voice {
    fn render(&mut self, mix: &mut [[i32; 2]], rate: u32, peak: i32, end: i32) {
        let step = (((self.pitch as u64) << 26) / rate as u64) as i32;
        let other = (step >> 2).wrapping_mul(self.ratio);
        let rise = (mix.len() / 16).max(1);
        let fall = (mix.len() - rise.min(mix.len())).max(1);
        let (right, left) = (self.side, 256 - self.side);
        for (i, out) in mix.iter_mut().enumerate() {
            let volume = if i < rise { self.last + (peak - self.last) * i as i32 / rise as i32 } else { peak + (end - peak) * (i - rise) as i32 / fall as i32 };
            let before = self.phase;
            self.phase = before.wrapping_add(step);
            let wave = if self.rough != 0 {
                if (before ^ self.phase) as u32 >> 29 != 0 {
                    self.hold = (self.hold as u32).wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F) as i32;
                }
                self.hold >> 17
            } else {
                self.other = self.other.wrapping_add(other);
                let moved = (sin(self.other >> 16) * self.colour).wrapping_shl(10);
                sin(self.phase.wrapping_add(moved) >> 16)
            };
            let s = wave * volume / ONE;
            out[0] += (s * left) >> 8;
            out[1] += (s * right) >> 8;
        }
    }
}
