//! Test sounds.

/// Samples per second.
const RATE: f32 = 48_000.0;
/// A quarter of the full range: loud enough next to a picture's sound.
const LEVEL: f32 = 8192.0;
/// Seconds of a sweep.
const SWEEP: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Left,
    Right,
    Both,
    /// From 40 Hz to 15 kHz, again and again.
    Sweep,
    /// Short, once.
    Beep,
}

impl Tone {
    /// Those that go on, by their names for the shell.
    pub fn from_name(name: &str) -> Option<Self> {
        let at = luneo_beam_home::TONES.iter().position(|t| *t == name)?;
        Some([Self::Left, Self::Right, Self::Both, Self::Sweep][at])
    }

    /// So many seconds are enough to hear all of it.
    pub fn seconds(self) -> u32 {
        if self == Self::Sweep { SWEEP as u32 } else { 3 }
    }
}

/// Makes the samples of a tone.
#[derive(Clone, Copy, Default)]
pub struct Player {
    tone: Option<Tone>,
    /// In turns, 0 to 1.
    phase: f32,
    hz: f32,
    /// 0 to 1: a hard start or end would crack.
    level: f32,
    left: u32,
}

impl Player {
    pub const fn new() -> Self {
        Self { tone: None, phase: 0.0, hz: 0.0, level: 0.0, left: 0 }
    }

    pub fn play(&mut self, tone: Option<Tone>) {
        match tone {
            Some(tone) => {
                let (hz, left) = match tone {
                    Tone::Sweep => (40.0, u32::MAX),
                    Tone::Beep => (1000.0, RATE as u32 / 25),
                    _ => (440.0, u32::MAX),
                };
                (self.tone, self.hz, self.left) = (Some(tone), hz, left);
            }
            None => self.left = 0,
        }
    }

    /// The same, but it ends by itself.
    pub fn play_for(&mut self, tone: Tone, seconds: u32) {
        self.play(Some(tone));
        self.left = seconds * RATE as u32;
    }

    pub fn is_silent(&self) -> bool {
        self.tone.is_none()
    }

    pub fn sample(&mut self) -> [i16; 2] {
        let Some(tone) = self.tone else { return [0; 2] };
        self.level = (self.level + if self.left > 0 { 0.005 } else { -0.005 }).clamp(0.0, 1.0);
        if self.left == 0 && self.level == 0.0 {
            self.tone = None;
            return [0; 2];
        }
        self.left -= (self.left > 0 && self.left < u32::MAX) as u32;
        if tone == Tone::Sweep {
            // ln(15000 / 40) = 5.93
            self.hz *= 1.0 + 5.93 / (SWEEP * RATE);
            if self.hz > 15_000.0 {
                self.hz = 40.0;
            }
        }
        self.phase += self.hz / RATE;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        let value = (sine(self.phase) * self.level * LEVEL) as i16;
        [if tone == Tone::Right { 0 } else { value }, if tone == Tone::Left { 0 } else { value }]
    }
}

/// Of 0 to 1 turns, within 0.1 %.
fn sine(turns: f32) -> f32 {
    let x = if turns < 0.5 { turns } else { turns - 1.0 } * 2.0;
    let abs = |v: f32| if v < 0.0 { -v } else { v };
    let y = 4.0 * x * (1.0 - abs(x));
    0.225 * (y * abs(y) - y) + y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_is_one() {
        for i in 0..1000 {
            let t = i as f32 / 1000.0;
            assert!((sine(t) - (t * std::f32::consts::TAU).sin()).abs() < 0.002, "{t}");
        }
    }

    #[test]
    fn tones_have_their_side_start_softly_and_end() {
        let mut p = Player::new();
        assert_eq!(p.sample(), [0, 0]);
        p.play(Some(Tone::Left));
        let samples: Vec<_> = (0..4800).map(|_| p.sample()).collect();
        assert!(samples.iter().all(|s| s[1] == 0) && samples.iter().any(|s| s[0] > 8000));
        assert!(samples.windows(2).all(|w| w[0][0].abs_diff(w[1][0]) < 1200));
        p.play(None);
        for _ in 0..300 {
            p.sample();
        }
        assert!(p.is_silent());
        p.play(Some(Tone::Beep));
        assert!((0..4800).filter(|_| p.sample()[1] != 0).count() > 1900 && p.is_silent());
        p.play(Some(Tone::Sweep));
        for _ in 0..48_000 * 30 {
            let [l, r] = p.sample();
            assert!(l == r && l.unsigned_abs() <= LEVEL as u16);
        }
    }
}
